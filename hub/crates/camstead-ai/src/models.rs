//! The models on disk: `<root>/<model id>/<file>`, each file written as
//! `<file>.part` while it downloads, checked against its size and SHA-256,
//! then renamed. A file is only ever used once it has its final name, so a
//! cut download or a changed file never loads.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::AiError;
use crate::catalog::{ModelFile, Spec};

/// The hub's model folder.
#[derive(Debug, Clone)]
pub struct Models {
    root: PathBuf,
}

impl Models {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn dir(&self, spec: &Spec) -> PathBuf {
        self.root.join(spec.id)
    }

    pub fn path(&self, spec: &Spec, file: &str) -> PathBuf {
        self.dir(spec).join(file)
    }

    /// Every file is there with its size (checked by hash when it came).
    pub fn installed(&self, spec: &Spec) -> bool {
        spec.files
            .iter()
            .all(|f| fs::metadata(self.path(spec, f.name)).is_ok_and(|m| m.len() == f.size))
    }

    /// Bytes of `spec` already on disk, finished or not.
    pub fn bytes_on_disk(&self, spec: &Spec) -> u64 {
        spec.files
            .iter()
            .map(|f| {
                let done = fs::metadata(self.path(spec, f.name)).map_or(0, |m| m.len());
                let part = fs::metadata(self.part(spec, f)).map_or(0, |m| m.len());
                done.max(part)
            })
            .sum()
    }

    fn part(&self, spec: &Spec, f: &ModelFile) -> PathBuf {
        self.dir(spec).join(format!("{}.part", f.name))
    }

    /// Starts writing `file` of `spec` (any earlier attempt is dropped).
    pub fn incoming(&self, spec: &Spec, file: &ModelFile) -> Result<Incoming, AiError> {
        let dir = self.dir(spec);
        fs::create_dir_all(&dir).map_err(|e| io(&dir, &e))?;
        let part = self.part(spec, file);
        let out = fs::File::create(&part).map_err(|e| io(&part, &e))?;
        Ok(Incoming {
            out,
            part,
            done: self.path(spec, file.name),
            hasher: Sha256::new(),
            written: 0,
            expected: *file,
        })
    }

    /// Removes `spec`'s files.
    pub fn remove(&self, spec: &Spec) -> Result<(), AiError> {
        let dir = self.dir(spec);
        match fs::remove_dir_all(&dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io(&dir, &e)),
        }
    }

    /// Removes folders of models the catalog no longer lists (an update
    /// replaced them) and parts left by a stopped hub.
    pub fn tidy(&self, keep: &[&Spec]) {
        let Ok(entries) = fs::read_dir(&self.root) else { return };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            match keep.iter().find(|s| s.id == name) {
                None => {
                    let _ = fs::remove_dir_all(e.path());
                }
                Some(spec) => {
                    for f in spec.files {
                        let _ = fs::remove_file(self.part(spec, f));
                    }
                }
            }
        }
    }
}

fn io(p: &Path, e: &std::io::Error) -> AiError {
    AiError::BadFile {
        file: p.display().to_string(),
        reason: e.to_string(),
    }
}

/// A model file being downloaded.
#[derive(Debug)]
pub struct Incoming {
    out: fs::File,
    part: PathBuf,
    done: PathBuf,
    hasher: Sha256,
    written: u64,
    expected: ModelFile,
}

impl Incoming {
    /// The next bytes; refused once there are more than the file has.
    pub fn write(&mut self, chunk: &[u8]) -> Result<(), AiError> {
        self.written = self.written.saturating_add(chunk.len() as u64);
        if self.written > self.expected.size {
            return Err(self.fail("longer than expected"));
        }
        self.hasher.update(chunk);
        self.out.write_all(chunk).map_err(|e| io(&self.part, &e))
    }

    pub fn written(&self) -> u64 {
        self.written
    }

    /// Checks size and hash and gives the file its name; removes it if
    /// either is wrong.
    pub fn finish(self) -> Result<PathBuf, AiError> {
        if self.written != self.expected.size {
            return Err(self.fail(&format!("{} bytes, expected {}", self.written, self.expected.size)));
        }
        let got = hex(&self.hasher.clone().finalize());
        if got != self.expected.sha256 {
            return Err(self.fail("SHA-256 doesn't match the catalog"));
        }
        self.out.sync_all().map_err(|e| io(&self.part, &e))?;
        fs::rename(&self.part, &self.done).map_err(|e| io(&self.done, &e))?;
        Ok(self.done)
    }

    fn fail(&self, why: &str) -> AiError {
        let _ = fs::remove_file(&self.part);
        AiError::BadFile {
            file: self.expected.name.into(),
            reason: why.into(),
        }
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The SHA-256 of a file, hex.
pub fn sha256_file(p: &Path) -> Result<String, AiError> {
    let mut f = fs::File::open(p).map_err(|e| io(p, &e))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = std::io::Read::read(&mut f, &mut buf).map_err(|e| io(p, &e))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Task;

    const BODY: &[u8] = b"hello model";
    // sha256("hello model")
    const SHA: &str = "a4ec1b4b6f8e1a1b9d6ba3a3c1a6e8e1fb0bd0d1f2b8a1a0d4f9f8d8b1c0e0a1";

    fn spec(sha: &'static str) -> Spec {
        Spec {
            id: "test-model",
            task: Task::Detection,
            title: "t",
            licence: "MIT",
            source: "s",
            files: Box::leak(Box::new([ModelFile {
                name: "m.onnx",
                url: "https://x",
                sha256: sha,
                size: 11,
            }])),
            tiers: &[],
            side: 0,
        }
    }

    fn real_sha() -> &'static str {
        Box::leak(hex(&Sha256::digest(BODY)).into_boxed_str())
    }

    #[test]
    fn a_file_is_named_only_once_its_hash_and_size_match() {
        let tmp = std::env::temp_dir().join(format!("camstead-ai-models-{}", std::process::id()));
        let models = Models::new(&tmp);
        let good = spec(real_sha());
        let mut inc = models.incoming(&good, &good.files[0]).unwrap();
        inc.write(&BODY[..5]).unwrap();
        assert!(!models.installed(&good));
        assert_eq!(models.bytes_on_disk(&good), 5);
        inc.write(&BODY[5..]).unwrap();
        let path = inc.finish().unwrap();
        assert!(models.installed(&good));
        assert_eq!(sha256_file(&path).unwrap(), real_sha());

        // A wrong hash: nothing named, the part removed.
        let bad = spec(SHA);
        models.remove(&bad).unwrap();
        let mut inc = models.incoming(&bad, &bad.files[0]).unwrap();
        inc.write(BODY).unwrap();
        assert!(matches!(inc.finish(), Err(AiError::BadFile { .. })));
        assert!(!models.installed(&bad));
        assert_eq!(models.bytes_on_disk(&bad), 0);

        // Too long.
        let mut inc = models.incoming(&good, &good.files[0]).unwrap();
        assert!(inc.write(b"hello model, and more").is_err());

        models.tidy(&[]);
        assert!(!models.dir(&good).exists());
        let _ = fs::remove_dir_all(&tmp);
    }
}
