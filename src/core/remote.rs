use crate::core::object::{Object, read_object, write_object, object_path};
use crate::core::repo;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Remote {
    pub name: String,
    pub url: String,
}

pub fn remotes_dir(root: &Path) -> std::io::Result<std::path::PathBuf> {
    let d = root.join(".rev").join("remotes");
    fs::create_dir_all(&d)?;
    Ok(d)
}

pub fn list_remotes(root: &Path) -> std::io::Result<Vec<Remote>> {
    let d = remotes_dir(root)?;
    let mut out = Vec::new();
    for e in fs::read_dir(d)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().to_string();
        let content = fs::read_to_string(e.path())?.trim().to_string();
        out.push(Remote { name, url: content });
    }
    Ok(out)
}

pub fn add_remote(root: &Path, name: &str, url: &str) -> std::io::Result<()> {
    let d = remotes_dir(root)?;
    fs::write(d.join(name), url)?;
    Ok(())
}

pub fn remove_remote(root: &Path, name: &str) -> std::io::Result<()> {
    fs::remove_file(remotes_dir(root)?.join(name))?;
    Ok(())
}

pub fn get_remote(root: &Path, name: &str) -> std::io::Result<Option<Remote>> {
    Ok(list_remotes(root)?.into_iter().find(|r| r.name == name))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RefUpdate {
    pub ref_name: String,
    pub old_hash: Option<String>,
    pub new_hash: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RefInfo {
    pub ref_name: String,
    pub hash: String,
}

pub async fn http_get(url: &str) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let resp = reqwest::get(url).await?;
    let text = resp.text().await?;
    Ok(text)
}

pub async fn http_put(url: &str, body: &[u8]) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let client = reqwest::Client::new();
    client.put(url).body(body.to_vec()).send().await?;
    Ok(())
}
