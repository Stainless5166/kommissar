//! Does with a document what the application does.

use kommissar_model::{Area, Job};
use kommissar_pdf::{Viewer, contents, redact, verify};

pub fn use_document(data: &[u8]) {
    if let Ok(viewer) = Viewer::new(data) {
        for page in 1..=viewer.sizes().len().min(3) {
            let _ = viewer.render(u32::try_from(page).unwrap(), 100);
        }
    }
    let Ok(contents) = contents(data) else { return };

    // Every occurrence of what is probably there, and an area.
    let job = Job {
        terms: vec!["quill".into(), "an".into()],
        areas: vec![Area {
            page: 1,
            x0: 10.0,
            y0: 10.0,
            x1: 60.0,
            y1: 40.0,
        }],
        ..Job::default()
    };
    for flatten in [false, true] {
        let job = Job {
            flatten,
            ..job.clone()
        };
        // Refusing is always allowed. A result has to be right.
        if let Ok((output, _)) = redact(data, &job) {
            assert!(verify(&output, &job).unwrap().is_clean());
            let after = kommissar_pdf::contents(&output).unwrap();
            assert_eq!(after.pages.len(), contents.pages.len());
        }
    }
}
