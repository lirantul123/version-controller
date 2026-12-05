use std::fs;
use std::path::Path;
pub fn init(root: &Path) -> std::io::Result<()> {
    let rev = root.join(".rev");
    fs::create_dir_all(rev.join("objects"))?;
    fs::create_dir_all(rev.join("refs").join("heads"))?;
    fs::write(rev.join("HEAD"), "ref: refs/heads/main\n")?;
    Ok(())
}
pub fn is_repo(root: &Path) -> bool {
    root.join(".rev").exists()
}
