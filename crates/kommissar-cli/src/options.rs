//! Reads the arguments of the document commands.

use std::ffi::OsString;
use std::path::PathBuf;

use kommissar_model::{Area, Job};

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Options {
    pub input: PathBuf,
    pub output: Option<PathBuf>,
    pub force: bool,
    pub job: Job,
}

/// Reads `args`. `lines` returns the content of a file of terms.
pub(crate) fn parse(
    args: &[OsString],
    lines: impl Fn(&OsString) -> Result<String, String>,
) -> Result<Options, String> {
    let mut options = Options::default();
    let mut input = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || {
            let name = arg.display();
            args.next().ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.to_str() {
            Some("-o" | "--output") => options.output = Some(value()?.into()),
            Some("--force") => options.force = true,
            Some("--flatten") => options.job.flatten = true,
            Some("--term") => {
                let term = value()?.to_str().ok_or("--term is not valid text")?;
                options.job.terms.push(term.into());
            }
            Some("--terms-file") => {
                let text = lines(value()?)?;
                let terms = text.lines().map(str::trim).filter(|l| !l.is_empty());
                options.job.terms.extend(terms.map(Into::into));
            }
            Some("--area") => {
                let area = value()?.to_str().and_then(area);
                let area = area.ok_or("--area has the form PAGE:X0,Y0,X1,Y1")?;
                options.job.areas.push(area);
            }
            Some(other) if other.starts_with('-') => return Err(format!("unknown option {other}")),
            _ if input.is_none() => input = Some(arg.into()),
            _ => return Err("only one file can be given".into()),
        }
    }
    options.input = input.ok_or("no file given")?;
    if options.job.areas.is_empty() && options.job.terms.is_empty() {
        return Err("nothing to look for: use --term, --terms-file or --area".into());
    }
    if options.job.terms.iter().any(|t| t.trim().is_empty()) {
        return Err("--term is empty".into());
    }
    Ok(options)
}

fn area(text: &str) -> Option<Area> {
    let (page, corners) = text.split_once(':')?;
    let corners: Result<Vec<f64>, _> = corners.split(',').map(str::parse).collect();
    match corners.ok()?[..] {
        [x0, y0, x1, y1] => Some(Area {
            page: page.parse().ok()?,
            x0,
            y0,
            x1,
            y1,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[&str]) -> Result<Options, String> {
        let args: Vec<_> = args.iter().map(OsString::from).collect();
        parse(&args, |_| Ok(" Anna \n\nBob\r\n".into()))
    }

    #[test]
    fn reads_everything() {
        let options = read(&[
            "in.pdf",
            "-o",
            "out.pdf",
            "--term",
            "-x",
            "--terms-file",
            "f",
            "--area",
            "2:1,2,3.5,4",
            "--flatten",
        ]);
        let options = options.unwrap();
        assert_eq!(options.input, PathBuf::from("in.pdf"));
        assert_eq!(options.job.terms, ["-x", "Anna", "Bob"]);
        assert_eq!(
            (options.job.areas[0].page, options.job.areas[0].x1),
            (2, 3.5)
        );
        assert!(options.job.flatten && !options.force);
    }

    #[test]
    fn rejects_mistakes() {
        for args in [
            &["--term", "a"][..],
            &["in.pdf"],
            &["in.pdf", "--term"],
            &["in.pdf", "--term", " "],
            &["in.pdf", "other.pdf", "--term", "a"],
            &["in.pdf", "--area", "1:2,3,4"],
            &["in.pdf", "--term", "a", "--unknown"],
        ] {
            assert!(read(args).is_err(), "{args:?}");
        }
    }
}
