use crate::core::hash::sha256;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub enum Object {
    Blob(Vec<u8>),
    Tree(Vec<(String, String, String)>), // mode, name, hash
    Commit {
        tree: String,
        parents: Vec<String>,
        author: String,
        message: String,
    },
}

impl Object {
    pub fn serialize(&self) -> Vec<u8> {
        match self {
            Object::Blob(b) => {
                let mut v = b"blob ".to_vec();
                v.extend_from_slice(b.len().to_string().as_bytes());
                v.push(0);
                v.extend_from_slice(b);
                v
            }
            Object::Tree(entries) => {
                let mut v = b"tree ".to_vec();
                let mut body = Vec::new();
                for (mode, name, hash) in entries {
                    body.extend_from_slice(mode.as_bytes());
                    body.push(b' ');
                    body.extend_from_slice(name.as_bytes());
                    body.push(b' ');
                    body.extend_from_slice(hash.as_bytes());
                    body.push(b'\n');
                }
                v.extend_from_slice(body.len().to_string().as_bytes());
                v.push(0);
                v.extend_from_slice(&body);
                v
            }
            Object::Commit { tree, parents, author, message } => {
                let mut body = String::new();
                body.push_str(&format!("tree {}\n", tree));
                for p in parents {
                    body.push_str(&format!("parent {}\n", p));
                }
                body.push_str(&format!("author {}\n", author));
                body.push_str(&format!("\n{}\n", message));
                let mut v = b"commit ".to_vec();
                v.extend_from_slice(body.len().to_string().as_bytes());
                v.push(0);
                v.extend_from_slice(body.as_bytes());
                v
            }
        }
    }
    pub fn hash(&self) -> String {
        sha256(&self.serialize())
    }
}

pub fn object_path(root: &Path, hash: &str) -> PathBuf {
    let (dir, file) = hash.split_at(2);
    root.join(".rev").join("objects").join(dir).join(file)
}

pub fn write_object(root: &Path, obj: &Object) -> std::io::Result<String> {
    let h = obj.hash();
    let p = object_path(root, &h);
    if !p.exists() {
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&p, obj.serialize())?;
    }
    Ok(h)
}

pub fn read_object(root: &Path, hash: &str) -> std::io::Result<Object> {
    let p = object_path(root, hash);
    let data = fs::read(&p)?;

    // Integrity verification: the SHA-256 of the stored content must match the filename hash
    let actual = sha256(&data);
    if actual != hash {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "object hash mismatch: expected {}, got {} (corrupted object)",
                hash, actual
            ),
        ));
    }

    // parse minimal
    let null = data.iter().position(|&b| b == 0).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, "object missing null terminator")
    })?;
    let header = std::str::from_utf8(&data[..null]).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, "object header is not valid UTF-8")
    })?;
    let (typ, _) = header.split_once(' ').ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, "object header missing type")
    })?;
    let body = &data[null + 1..];
    match typ {
        "blob" => Ok(Object::Blob(body.to_vec())),
        "tree" => {
            let mut entries = Vec::new();
            for line in String::from_utf8_lossy(body).lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() == 3 {
                    entries.push((parts[0].to_string(), parts[1].to_string(), parts[2].to_string()));
                }
            }
            Ok(Object::Tree(entries))
        }
        "commit" => {
            let text = String::from_utf8_lossy(body);
            let mut tree = String::new();
            let mut parents = Vec::new();
            let mut author = String::new();
            let mut message = String::new();
            let mut in_msg = false;
            for line in text.lines() {
                if in_msg {
                    if !message.is_empty() { message.push('\n'); }
                    message.push_str(line);
                } else if line.is_empty() {
                    in_msg = true;
                } else if let Some(v) = line.strip_prefix("tree ") {
                    tree = v.to_string();
                } else if let Some(v) = line.strip_prefix("parent ") {
                    parents.push(v.to_string());
                } else if let Some(v) = line.strip_prefix("author ") {
                    author = v.to_string();
                }
            }
            Ok(Object::Commit { tree, parents, author, message })
        }
        _ => Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "unknown object type")),
    }
}

/// Verify that an object on disk matches its expected content hash.
/// Returns Ok(()) if the object is intact, Err otherwise.
pub fn verify_object(root: &Path, hash: &str) -> std::io::Result<()> {
    let p = object_path(root, hash);
    if !p.exists() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("object {} not found", hash),
        ));
    }
    let data = fs::read(&p)?;
    let actual = sha256(&data);
    if actual != hash {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "object hash mismatch: expected {}, got {} (corrupted)",
                hash, actual
            ),
        ));
    }
    // Also verify it parses as a known object type
    read_object(root, hash)?;
    Ok(())
}
