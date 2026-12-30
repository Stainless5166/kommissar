//! Writes the test documents to a directory.

use std::path::PathBuf;

fn main() -> std::io::Result<()> {
    let Some(directory) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: kommissar-testdocs DIRECTORY");
        std::process::exit(2);
    };
    std::fs::create_dir_all(&directory)?;
    let path = directory.join("hostile.pdf");
    std::fs::write(&path, kommissar_testdocs::hostile_pdf())?;
    println!("{}", path.display());
    Ok(())
}
