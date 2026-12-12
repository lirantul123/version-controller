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

pub fn read_head_commit(root: &Path) -> Option<String> {
    let head = fs::read_to_string(root.join(".rev").join("HEAD")).ok()?;
    let head = head.trim();
    if let Some(r) = head.strip_prefix("ref: ") {
        fs::read_to_string(root.join(".rev").join(r)).ok().map(|s| s.trim().to_string())
    } else {
        Some(head.to_string())
    }
}
