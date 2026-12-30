//! Messages exchanged with a worker.
//!
//! Each message is a little-endian `u32` byte count followed by that many
//! bytes of JSON. Example messages live in `protocol/examples` and are checked
//! by both the Rust and the C++ tests.

use std::io::{self, Read, Write};

use kommissar_model::{
    Job, Kind, Leftovers, Occurrences, PageSize, Position, Refusal, Rendered, Report, Scan,
    Selection,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// Version of the protocol. Both sides must use the same one.
pub const PROTOCOL_VERSION: u32 = 1;

/// Largest accepted message. Page images do not travel in messages.
pub const MAX_MESSAGE: u32 = 16 * 1024 * 1024;

/// A request to the worker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// Chosen by the caller and repeated in the response.
    pub id: u32,
    /// What to do.
    #[serde(flatten)]
    pub call: Call,
}

/// The operations a worker can be asked for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params", rename_all = "snake_case")]
pub enum Call {
    /// Must be the first request on every connection.
    Hello {
        /// The caller's [`PROTOCOL_VERSION`].
        protocol: u32,
    },
    /// Opens the first file for display. Answered with the [`PageSize`] of
    /// every page.
    Open,
    /// Draws a page of the first file and writes its pixels to the start of the
    /// second one. Answered with a [`Rendered`].
    Page {
        /// Page number, starting at 1.
        page: u32,
        /// Wanted width in pixels. The result can be smaller.
        width: u32,
    },
    /// Looks for a text in the first file. Answered with [`Occurrences`].
    Find {
        /// The text.
        text: String,
    },
    /// Reads the text of the first file between two points, as when a user drags
    /// the mouse from one to the other. Answered with a [`Selection`].
    Select {
        /// Page number, starting at 1.
        page: u32,
        /// Where the selection starts.
        from: Position,
        /// Where it ends. Can be before the start.
        to: Position,
    },
    /// Looks for personal data in the first file. Answered with a [`Scan`].
    Scan {
        /// What to look for.
        kinds: Vec<Kind>,
    },
    /// Redacts the first file and writes the result to the second one.
    /// Answered with a [`Report`].
    Redact(Job),
    /// Searches the first file for what the job describes. Answered with
    /// [`Leftovers`].
    Verify(Job),
}

/// Every possible result, as sent by the worker. The caller knows from its
/// request which one to expect.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Answer {
    /// To [`Call::Hello`].
    Hello(Hello),
    /// To [`Call::Open`].
    Pages(Vec<PageSize>),
    /// To [`Call::Page`].
    Rendered(Rendered),
    /// To [`Call::Find`].
    Occurrences(Occurrences),
    /// To [`Call::Select`].
    Selection(Selection),
    /// To [`Call::Scan`].
    Scan(Scan),
    /// To [`Call::Redact`].
    Report(Report),
    /// To [`Call::Verify`].
    Leftovers(Leftovers),
}

/// The worker's answer to one request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response<T> {
    /// The `id` of the request being answered.
    pub id: u32,
    /// The result, or why there is none.
    #[serde(flatten)]
    pub outcome: Outcome<T>,
}

/// Success or failure of a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome<T> {
    /// The request succeeded.
    Result(T),
    /// The request failed.
    Error(ErrorCode),
}

/// Reasons a request can fail. Codes only, so that nothing from a document can
/// reach a log or an error dialog this way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The caller speaks another protocol version.
    UnsupportedProtocol,
    /// The connection did not start with `hello`, or repeated it.
    UnexpectedRequest,
    /// The worker was started without the files it needs, or cannot use them.
    File,
    /// The answer is over [`MAX_MESSAGE`]. It is never cut short instead.
    TooManyFindings,
    /// The document was read, but is not acceptable.
    Refused(Refusal),
}

/// Answer to [`Call::Hello`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// The worker's [`PROTOCOL_VERSION`].
    pub protocol: u32,
    /// The worker's release version.
    pub version: String,
    /// Restrictions active in the worker. A worker that cannot apply all of
    /// them exits instead of answering.
    pub sandbox: Vec<String>,
    /// File formats this worker supports.
    pub formats: Vec<String>,
}

/// Writes one message.
///
/// # Errors
/// Fails if the message is over [`MAX_MESSAGE`] or cannot be written.
pub fn write_message(out: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    let length = u32::try_from(body.len())
        .ok()
        .filter(|n| *n <= MAX_MESSAGE)
        .ok_or_else(|| invalid("message too large"))?;
    out.write_all(&length.to_le_bytes())?;
    out.write_all(&body)?;
    out.flush()
}

/// Reads one message, or `None` if the other side closed the connection
/// between messages.
///
/// # Errors
/// Fails if the message is cut short, over [`MAX_MESSAGE`], or not understood.
pub fn read_message<T: DeserializeOwned>(input: &mut impl Read) -> io::Result<Option<T>> {
    let mut length = [0; 4];
    let mut filled = 0;
    while filled < length.len() {
        match input.read(&mut length[filled..]) {
            Ok(0) if filled == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let length = u32::from_le_bytes(length);
    if length > MAX_MESSAGE {
        return Err(invalid("message too large"));
    }
    let mut body = vec![0; length as usize];
    input.read_exact(&mut body)?;
    // The parser's own error can quote the input, so it is not passed on.
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|_| invalid("message not understood"))
}

fn invalid(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello() -> Request {
        Request {
            id: 1,
            call: Call::Hello { protocol: 1 },
        }
    }

    #[test]
    fn messages_survive_a_round_trip() {
        let mut wire = Vec::new();
        write_message(&mut wire, &hello()).unwrap();
        write_message(&mut wire, &hello()).unwrap();
        let mut input = wire.as_slice();
        assert_eq!(read_message(&mut input).unwrap(), Some(hello()));
        assert_eq!(read_message(&mut input).unwrap(), Some(hello()));
        assert_eq!(read_message::<Request>(&mut input).unwrap(), None);
    }

    #[test]
    fn every_truncation_is_an_error() {
        let mut wire = Vec::new();
        write_message(&mut wire, &hello()).unwrap();
        for cut in 1..wire.len() {
            assert!(
                read_message::<Request>(&mut &wire[..cut]).is_err(),
                "cut at {cut}"
            );
        }
    }

    #[test]
    fn oversized_messages_are_refused_before_reading_them() {
        let wire = (MAX_MESSAGE + 1).to_le_bytes();
        let error = read_message::<Request>(&mut wire.as_slice()).unwrap_err();
        assert_eq!(error.to_string(), "message too large");
        let big = "x".repeat(MAX_MESSAGE as usize);
        assert!(write_message(&mut Vec::new(), &big).is_err());
    }

    #[test]
    fn errors_do_not_quote_the_message() {
        let mut wire = Vec::new();
        write_message(&mut wire, &"Zebedee Quill").unwrap();
        let error = read_message::<Request>(&mut wire.as_slice()).unwrap_err();
        assert!(!format!("{error:?}").contains("Zebedee"));
    }

    /// The C++ tests read these same files.
    #[test]
    fn examples_match_the_rust_types() {
        fn check<T: Serialize + DeserializeOwned>(json: &str) {
            let typed: T = serde_json::from_str(json).unwrap();
            let raw: serde_json::Value = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_value(typed).unwrap(), raw);
        }
        check::<Request>(include_str!(
            "../../../protocol/examples/hello-request.json"
        ));
        check::<Response<Hello>>(include_str!(
            "../../../protocol/examples/hello-response.json"
        ));
        check::<Response<Hello>>(include_str!(
            "../../../protocol/examples/error-response.json"
        ));
        check::<Request>(include_str!(
            "../../../protocol/examples/redact-request.json"
        ));
        check::<Request>(include_str!("../../../protocol/examples/scan-request.json"));
        check::<Response<Scan>>(include_str!(
            "../../../protocol/examples/scan-response.json"
        ));
        check::<Response<Report>>(include_str!(
            "../../../protocol/examples/redact-response.json"
        ));
        check::<Request>(include_str!("../../../protocol/examples/open-request.json"));
        check::<Response<Vec<PageSize>>>(include_str!(
            "../../../protocol/examples/open-response.json"
        ));
        check::<Request>(include_str!("../../../protocol/examples/page-request.json"));
        check::<Response<Rendered>>(include_str!(
            "../../../protocol/examples/page-response.json"
        ));
        check::<Request>(include_str!("../../../protocol/examples/find-request.json"));
        check::<Response<Occurrences>>(include_str!(
            "../../../protocol/examples/find-response.json"
        ));
        check::<Request>(include_str!(
            "../../../protocol/examples/select-request.json"
        ));
        check::<Response<Selection>>(include_str!(
            "../../../protocol/examples/select-response.json"
        ));
        check::<Response<Report>>(include_str!(
            "../../../protocol/examples/refused-response.json"
        ));
    }
}
