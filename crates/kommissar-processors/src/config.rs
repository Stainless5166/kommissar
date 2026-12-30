//! The settings file.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

/// All global settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Who reads text in pictures.
    pub ocr: Ocr,
}

/// Settings for text recognition. Those of processors that are not chosen are
/// kept, so that changing back and forth loses nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ocr {
    /// The chosen processor.
    pub processor: Processor,
    /// For [`Processor::Tesseract`].
    pub tesseract: Tesseract,
    /// For [`Processor::Remote`].
    pub remote: Remote,
}

/// The processors for text recognition.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Processor {
    /// Text in pictures is not read.
    #[default]
    Off,
    /// A part of Kommissar.
    Internal,
    /// The Tesseract program installed on this computer.
    Tesseract,
    /// A service. Pictures of pages leave this computer.
    Remote,
}

/// How to run Tesseract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tesseract {
    /// Name or absolute path of the program.
    pub program: String,
    /// Languages, as Tesseract names them.
    pub languages: Vec<String>,
}

impl Default for Tesseract {
    fn default() -> Self {
        Self {
            program: "tesseract".into(),
            languages: vec!["eng".into()],
        }
    }
}

/// How to reach a service.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Remote {
    /// Address, starting with `https://`.
    pub uri: String,
    /// What it speaks.
    pub protocol: Protocol,
    /// How to sign in.
    pub auth: Auth,
}

/// What a service speaks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    /// Pictures and words in JSON.
    #[default]
    Json,
    /// Pictures uploaded as in a web form, words in JSON.
    Multipart,
}

/// How to sign in to a service.
///
/// `secret` is the name of an entry in the desktop's password store, never the
/// password or token itself, so the settings file can be read and copied.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub enum Auth {
    /// Not at all.
    #[default]
    None,
    /// With a token.
    Bearer {
        /// Name of the entry with the token.
        secret: String,
    },
    /// With a name and password.
    Basic {
        /// User name.
        user: String,
        /// Name of the entry with the password.
        secret: String,
    },
    /// With a key in a header of its own.
    Header {
        /// Name of the header.
        header: String,
        /// Name of the entry with the key.
        secret: String,
    },
}

impl Remote {
    /// Whether the settings are complete, and do not send pages unencrypted.
    #[must_use]
    pub fn is_usable(&self) -> bool {
        let auth = match &self.auth {
            Auth::None => true,
            Auth::Bearer { secret } => !secret.is_empty(),
            Auth::Basic { user, secret } => !user.is_empty() && !secret.is_empty(),
            Auth::Header { header, secret } => {
                let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-';
                !header.is_empty() && header.chars().all(allowed) && !secret.is_empty()
            }
        };
        auth && is_safe(&self.uri)
    }
}

/// Whether an address is encrypted, or on this computer.
fn is_safe(uri: &str) -> bool {
    let Some((scheme, rest)) = uri.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // A password in the address would end up in the settings file.
    if authority.contains('@') || uri.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !port.ends_with(']') => (host, Some(port)),
        _ => (authority, None),
    };
    let port_is_valid = port.is_none_or(|p| p.parse::<u16>().is_ok_and(|p| p > 0));
    let here = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    !host.is_empty() && port_is_valid && (scheme == "https" || (scheme == "http" && here))
}

impl Config {
    /// Where the settings are for this user.
    #[must_use]
    pub fn path() -> Option<PathBuf> {
        let absolute = |name| {
            env::var_os(name)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        let folder =
            absolute("XDG_CONFIG_HOME").or_else(|| Some(absolute("HOME")?.join(".config")));
        folder.map(|f| f.join("kommissar/config.toml"))
    }

    /// Reads the settings. A file that does not exist means the defaults.
    ///
    /// # Errors
    /// Fails if the file cannot be read or understood. It is never replaced by
    /// the defaults then, because the user may have switched something off.
    pub fn load(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(io::Error::other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    /// Writes the settings, all or nothing.
    ///
    /// # Errors
    /// Fails if the file cannot be written.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let text = toml::to_string(self).map_err(io::Error::other)?;
        let folder = path.parent().unwrap_or(Path::new("/"));
        fs::create_dir_all(folder)?;
        let mut file = NamedTempFile::new_in(folder)?;
        file.write_all(text.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_saving() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("new/config.toml");
        assert_eq!(Config::load(&path).unwrap(), Config::default());
        let mut config = Config::default();
        config.ocr.processor = Processor::Remote;
        config.ocr.remote = Remote {
            uri: "https://ocr.example.org/v1".into(),
            protocol: Protocol::Multipart,
            auth: Auth::Basic {
                user: "clinic".into(),
                secret: "ocr".into(),
            },
        };
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);

        // A mistake must not quietly become a default.
        for text in ["[ocr]\nprocesor = \"off\"", "[ocr]\nprocessor = \"cloud\""] {
            fs::write(&path, text).unwrap();
            assert!(Config::load(&path).is_err(), "{text}");
        }
        fs::write(&path, "[ocr]\nprocessor = \"tesseract\"").unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.ocr.tesseract, Tesseract::default());
    }

    #[test]
    fn pages_are_never_sent_unencrypted() {
        for uri in [
            "https://ocr.example.org",
            "https://ocr.example.org:8443/read?x=1",
            "http://localhost:8080/",
            "http://[::1]:80",
            "https://[2001:db8::1]/",
        ] {
            assert!(is_safe(uri), "{uri}");
        }
        for uri in [
            "",
            "ocr.example.org",
            "http://ocr.example.org",
            "http://localhost.example.org",
            "http://localhost@example.org",
            "https://user:password@example.org",
            "https://",
            "https://example.org:port/",
            "https://exa mple.org",
            "file:///etc/passwd",
        ] {
            assert!(!is_safe(uri), "{uri}");
        }
    }

    #[test]
    fn incomplete_sign_in_is_noticed() {
        let with = |auth| Remote {
            uri: "https://example.org".into(),
            auth,
            ..Remote::default()
        };
        let secret = || "ocr".to_string();
        assert!(with(Auth::None).is_usable());
        assert!(with(Auth::Bearer { secret: secret() }).is_usable());
        let header = |header: &str| Auth::Header {
            header: header.into(),
            secret: secret(),
        };
        assert!(with(header("X-Api-Key")).is_usable());
        for auth in [
            header("X-Key: 1\r\nOther"),
            Auth::Bearer {
                secret: String::new(),
            },
            Auth::Basic {
                user: String::new(),
                secret: secret(),
            },
        ] {
            assert!(!with(auth.clone()).is_usable(), "{auth:?}");
        }
    }
}
