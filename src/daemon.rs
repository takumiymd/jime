use crate::converter::Converter;
use crate::kana::{hiragana_to_katakana, to_halfwidth_katakana};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize)]
pub struct DaemonRequest {
    pub action: String,
    #[serde(default)]
    pub input: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DaemonSegment {
    pub reading: String,
    pub surface: String,
    pub candidates: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DaemonResponse {
    pub ok: bool,
    pub surface: String,
    pub reading: String,
    pub katakana: String,
    pub half_katakana: String,
    pub segments: Vec<DaemonSegment>,
    pub sentence_candidates: Vec<String>,
}

pub fn default_socket_path() -> PathBuf {
    match dirs::runtime_dir() {
        Some(dir) => dir.join("jime.sock"),
        None => PathBuf::from(format!("/tmp/jime-{}.sock", unsafe { libc::getuid() })),
    }
}

pub fn run_daemon(socket_path: Option<PathBuf>) -> io::Result<()> {
    let path = socket_path.unwrap_or_else(default_socket_path);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_socket() => fs::remove_file(&path)?,
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} already exists and is not a socket", path.display()),
            ))
        }
        Err(_) => {}
    }
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let mut converter = Converter::new();

    for s in listener.incoming().flatten() {
        let _ = handle_client(s, &mut converter);
    }
    Ok(())
}

fn handle_client(stream: UnixStream, converter: &mut Converter) -> io::Result<()> {
    let mut writer = stream.try_clone()?;
    let reader = BufReader::new(stream);

    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let req: DaemonRequest = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(_) => DaemonRequest {
                action: "convert".to_string(),
                input: line.trim().to_string(),
            },
        };

        let resp = match req.action.as_str() {
            "katakana" => {
                let res = converter.convert_romaji(&req.input);
                let kata = hiragana_to_katakana(&res.input_reading);
                let half = to_halfwidth_katakana(&res.input_reading);
                DaemonResponse {
                    ok: true,
                    surface: kata.clone(),
                    reading: res.input_reading,
                    katakana: kata,
                    half_katakana: half,
                    segments: Vec::new(),
                    sentence_candidates: Vec::new(),
                }
            }
            _ => {
                let is_ascii = req.input.is_ascii();
                let res = if is_ascii {
                    converter.convert_romaji(&req.input)
                } else {
                    converter.convert_hiragana(&req.input, None)
                };
                let surface = res.surface();
                let kata = hiragana_to_katakana(&res.normalized_reading);
                let half = to_halfwidth_katakana(&res.normalized_reading);
                let segments = res
                    .segments
                    .into_iter()
                    .map(|s| DaemonSegment {
                        reading: s.reading.clone(),
                        surface: s.current_surface().to_string(),
                        candidates: s.candidates.into_iter().map(|c| c.surface).collect(),
                    })
                    .collect();
                DaemonResponse {
                    ok: true,
                    surface,
                    reading: res.normalized_reading,
                    katakana: kata,
                    half_katakana: half,
                    segments,
                    sentence_candidates: res.sentence_candidates,
                }
            }
        };

        let out = serde_json::to_string(&resp).unwrap_or_default();
        writer.write_all(out.as_bytes())?;
        writer.write_all(b"\n")?;
        writer.flush()?;
    }
    Ok(())
}
