//! Any bytes as a message to the worker.
#![no_main]

use kommissar_engine::protocol::{Request, read_message, write_message};

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let mut data = data;
    while let Ok(Some(request)) = read_message::<Request>(&mut data) {
        // What was understood can be said again, and means the same.
        let mut wire = Vec::new();
        write_message(&mut wire, &request).unwrap();
        let again = read_message::<Request>(&mut wire.as_slice()).unwrap();
        assert_eq!(again, Some(request));
    }
});
