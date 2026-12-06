use crate::droidspaces::{validate_container_name, DroidspacesBackend};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub kind: String, // "dir" | "file" | "link" | "other"
    pub size: u64,
    pub modified: i64,
    pub permissions: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DirectoryListing {
    pub container: String,
    pub path: String,
    pub entries: Vec<FileEntry>,
}

pub struct FileService {
    backend: DroidspacesBackend,
    mock_files: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl FileService {
    pub fn new(backend: DroidspacesBackend) -> Self {
        let mut initial = BTreeMap::new();
        initial.insert(
            "/root/README.md".to_string(),
            b"# Mock Container\nThis is a sample file in mock mode.\n".to_vec(),
        );
        initial.insert(
            "/root/logs/app.log".to_string(),
            b"2026-12-04 04:00:01 INFO service started on port 8080\n2026-12-04 04:00:05 INFO ready\n"
                .to_vec(),
        );
        initial.insert(
            "/etc/hostname".to_string(),
            b"ubuntu-dev\n".to_vec(),
        );
        Self {
            backend,
            mock_files: Mutex::new(initial),
        }
    }

    pub async fn list_dir(&self, container: &str, raw_path: &str) -> Result<DirectoryListing, String> {
        validate_container_name(container)?;
        let norm_path = normalize_container_path(raw_path)?;

        if self.backend.is_mock() {
            return Ok(self.mock_list_dir(container, &norm_path));
        }

        // POSIX-compatible script working across Debian/Ubuntu/Arch (GNU) and Alpine/OpenWrt (BusyBox)
        let script = r#"
dir="$1"
if [ ! -d "$dir" ]; then
  echo "not a directory" >&2
  exit 1
fi
cd "$dir" || exit 1
for f in .[!.]* ..?* *; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  if [ -L "$f" ]; then kind="link"
  elif [ -d "$f" ]; then kind="dir"
  elif [ -f "$f" ]; then kind="file"
  else kind="other"; fi
  size=$(stat -c '%s' "$f" 2>/dev/null || wc -c < "$f" 2>/dev/null || echo 0)
  mtime=$(stat -c '%Y' "$f" 2>/dev/null || echo 0)
  perms=$(stat -c '%A' "$f" 2>/dev/null || ls -ld "$f" 2>/dev/null | awk '{print $1}')
  printf '%s\t%s\t%s\t%s\t%s\n' "$kind" "$size" "$mtime" "$perms" "$f"
done
"#;

        let out = self
            .backend
            .run_command(container, None, &["sh", "-c", script, "_", &norm_path], None)
            .await?;

        let text = String::from_utf8_lossy(&out);
        let mut entries = Vec::new();
        for line in text.lines() {
            let mut parts = line.splitn(5, '\t');
            let (Some(kind), Some(size_s), Some(mtime_s), Some(perms), Some(name)) = (
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next(),
            ) else {
                continue;
            };
            if name.is_empty() || name == "." || name == ".." {
                continue;
            }
            entries.push(FileEntry {
                path: join_posix(&norm_path, name),
                name: name.to_string(),
                kind: kind.to_string(),
                size: size_s.trim().parse().unwrap_or(0),
                modified: mtime_s.trim().parse().unwrap_or(0),
                permissions: perms.to_string(),
            });
        }

        sort_entries(&mut entries);
        Ok(DirectoryListing {
            container: container.to_string(),
            path: norm_path,
            entries,
        })
    }

    #[cfg(test)]
    pub async fn read_file_bytes(&self, container: &str, raw_path: &str) -> Result<(String, Vec<u8>), String> {
        validate_container_name(container)?;
        let norm_path = normalize_container_path(raw_path)?;
        let file_name = norm_path
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("download.bin")
            .to_string();

        if self.backend.is_mock() {
            let guard = self.mock_files.lock().unwrap();
            let bytes = guard
                .get(&norm_path)
                .cloned()
                .ok_or_else(|| format!("file not found: {}", norm_path))?;
            return Ok((file_name, bytes));
        }

        let bytes = self
            .backend
            .run_command(container, None, &["cat", "--", &norm_path], None)
            .await?;
        Ok((file_name, bytes))
    }

    pub fn spawn_download_stream(
        &self,
        container: &str,
        raw_path: &str,
    ) -> Result<(String, Option<tokio::process::Child>, Option<Vec<u8>>), String> {
        validate_container_name(container)?;
        let norm_path = normalize_container_path(raw_path)?;
        let file_name = norm_path
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("download.bin")
            .to_string();

        if self.backend.is_mock() {
            let guard = self.mock_files.lock().unwrap();
            let bytes = guard
                .get(&norm_path)
                .cloned()
                .ok_or_else(|| format!("file not found: {}", norm_path))?;
            return Ok((file_name, None, Some(bytes)));
        }

        let child = self
            .backend
            .spawn_stream_command(container, &["cat", "--", &norm_path], false)?;
        Ok((file_name, Some(child), None))
    }

    pub async fn write_uploaded_file(
        &self,
        container: &str,
        dir_path: &str,
        raw_filename: &str,
        bytes: &[u8],
    ) -> Result<String, String> {
        validate_container_name(container)?;
        let norm_dir = normalize_container_path(dir_path)?;
        let safe_name = sanitize_upload_filename(raw_filename)?;
        let dest = join_posix(&norm_dir, &safe_name);

        if self.backend.is_mock() {
            let mut guard = self.mock_files.lock().unwrap();
            guard.insert(dest.clone(), bytes.to_vec());
            return Ok(dest);
        }

        self.backend
            .run_command(
                container,
                None,
                &["sh", "-c", "cat > \"$1\"", "_", &dest],
                Some(bytes),
            )
            .await?;
        Ok(dest)
    }

    fn mock_list_dir(&self, container: &str, norm_path: &str) -> DirectoryListing {
        let guard = self.mock_files.lock().unwrap();
        let prefix = if norm_path == "/" {
            "/".to_string()
        } else {
            format!("{}/", norm_path)
        };
        let mut seen_dirs = std::collections::BTreeSet::new();
        let mut entries = Vec::new();

        for (full_path, data) in guard.iter() {
            if let Some(rest) = full_path.strip_prefix(&prefix) {
                if let Some((dir_name, _)) = rest.split_once('/') {
                    if seen_dirs.insert(dir_name.to_string()) {
                        entries.push(FileEntry {
                            name: dir_name.to_string(),
                            path: join_posix(norm_path, dir_name),
                            kind: "dir".to_string(),
                            size: 4096,
                            modified: 1764840000,
                            permissions: "drwxr-xr-x".to_string(),
                        });
                    }
                } else if !rest.is_empty() {
                    entries.push(FileEntry {
                        name: rest.to_string(),
                        path: full_path.clone(),
                        kind: "file".to_string(),
                        size: data.len() as u64,
                        modified: 1764840000,
                        permissions: "-rw-r--r--".to_string(),
                    });
                }
            }
        }

        sort_entries(&mut entries);
        DirectoryListing {
            container: container.to_string(),
            path: norm_path.to_string(),
            entries,
        }
    }
}

pub fn normalize_container_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.contains('\0') {
        return Err("path contains null byte".to_string());
    }
    let effective = if trimmed.is_empty() { "/root" } else { trimmed };
    let mut stack: Vec<&str> = Vec::new();
    for seg in effective.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            other => stack.push(other),
        }
    }
    if stack.is_empty() {
        Ok("/".to_string())
    } else {
        Ok(format!("/{}", stack.join("/")))
    }
}

pub fn sanitize_upload_filename(raw: &str) -> Result<String, String> {
    let name = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim();
    if name.is_empty() || name == "." || name == ".." {
        return Err("invalid upload filename".to_string());
    }
    if name.contains('\0') || name.contains('\n') || name.contains('\r') {
        return Err("filename contains control characters".to_string());
    }
    Ok(name.to_string())
}

fn join_posix(dir: &str, name: &str) -> String {
    if dir == "/" {
        format!("/{}", name)
    } else {
        format!("{}/{}", dir.trim_end_matches('/'), name)
    }
}

fn sort_entries(entries: &mut [FileEntry]) {
    entries.sort_by(|a, b| {
        let a_dir = a.kind == "dir";
        let b_dir = b.kind == "dir";
        b_dir
            .cmp(&a_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_paths_and_sanitizes_filenames() {
        assert_eq!(normalize_container_path("").unwrap(), "/root");
        assert_eq!(normalize_container_path("/root/../etc//hosts").unwrap(), "/etc/hosts");
        assert_eq!(normalize_container_path("/../../../").unwrap(), "/");
        assert!(normalize_container_path("/tmp/a\0b").is_err());

        assert_eq!(sanitize_upload_filename("C:\\foo\\bar.log").unwrap(), "bar.log");
        assert_eq!(sanitize_upload_filename("../../../evil.sh").unwrap(), "evil.sh");
        assert!(sanitize_upload_filename("..").is_err());
    }

    #[tokio::test]
    async fn mock_file_upload_list_and_download() {
        let svc = FileService::new(DroidspacesBackend::Mock);
        let uploaded = svc
            .write_uploaded_file("ubuntu-dev", "/root", "hello.txt", b"world")
            .await
            .unwrap();
        assert_eq!(uploaded, "/root/hello.txt");

        let listing = svc.list_dir("ubuntu-dev", "/root").await.unwrap();
        assert!(listing.entries.iter().any(|e| e.name == "hello.txt" && e.size == 5));

        let (fname, data) = svc.read_file_bytes("ubuntu-dev", "/root/hello.txt").await.unwrap();
        assert_eq!(fname, "hello.txt");
        assert_eq!(data, b"world");
    }
}
