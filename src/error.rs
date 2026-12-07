//! Error type shared by the whole application.

use std::fmt;

use crate::{tr, trf};

#[derive(Debug)]
pub enum SzError {
    Io(std::io::Error),
    /// Format specific failure with a human readable message.
    Format(String),
    /// Wrong or missing password.
    Password,
    /// The archive uses a method or format we don't implement.
    Unsupported(String),
    /// The archive bytes are damaged.
    Broken(String),
    /// The user pressed Stop.
    Cancelled,
    /// Anything else.
    Other(String),
}

pub type Result<T> = std::result::Result<T, SzError>;

impl fmt::Display for SzError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SzError::Io(e) => write!(f, "{e}"),
            SzError::Format(m) => write!(f, "{m}"),
            SzError::Password => write!(f, "The password is incorrect."),
            SzError::Unsupported(m) => write!(f, "Not supported: {m}"),
            SzError::Broken(m) => write!(f, "The file is broken: {m}"),
            SzError::Cancelled => write!(f, "Cancelled"),
            SzError::Other(m) => write!(f, "{m}"),
        }
    }
}

impl SzError {
    /// The message in the interface language, for the GUI. `Display` stays
    /// English: the command-line tool prints it and the app matches on it.
    pub fn ui_text(&self) -> String {
        ui_message(&self.to_string())
    }
}

/// Translate an error message made by [`SzError`]'s `Display` (also after it
/// was turned into a `String`, as job results are). Other text is returned
/// unchanged. Keep the templates in step with `Display` above.
pub fn ui_message(msg: &str) -> String {
    if msg == "The password is incorrect." {
        return tr!("The password is incorrect.").to_string();
    }
    if msg == "Cancelled" {
        return tr!("Cancelled").to_string();
    }
    if msg == "File not found inside the archive" {
        return tr!("File not found inside the archive").to_string();
    }
    if let Some(m) = msg.strip_prefix("Not supported: ") {
        return trf!("Not supported: {}", m);
    }
    if let Some(m) = msg.strip_prefix("The file is broken: ") {
        return trf!("The file is broken: {}", m);
    }
    msg.to_string()
}

impl std::error::Error for SzError {}

impl From<std::io::Error> for SzError {
    fn from(e: std::io::Error) -> Self {
        SzError::Io(e)
    }
}

impl From<zip::result::ZipError> for SzError {
    fn from(e: zip::result::ZipError) -> Self {
        use zip::result::ZipError as Z;
        match e {
            Z::InvalidPassword => SzError::Password,
            Z::UnsupportedArchive(m) => SzError::Unsupported(m.to_string()),
            Z::FileNotFound => SzError::Format("File not found inside the archive".into()),
            Z::InvalidArchive(m) => SzError::Broken(m.to_string()),
            Z::Io(io) => SzError::Io(io),
            other => SzError::Format(other.to_string()),
        }
    }
}

impl From<sevenz_rust2::Error> for SzError {
    fn from(e: sevenz_rust2::Error) -> Self {
        match e {
            sevenz_rust2::Error::Io(io, _) => SzError::Io(io),
            sevenz_rust2::Error::PasswordRequired => SzError::Password,
            sevenz_rust2::Error::ChecksumVerificationFailed => {
                SzError::Broken("CRC mismatch".into())
            }
            sevenz_rust2::Error::UnsupportedCompressionMethod(m) => SzError::Unsupported(m),
            other => SzError::Format(other.to_string()),
        }
    }
}

impl From<walkdir::Error> for SzError {
    fn from(e: walkdir::Error) -> Self {
        SzError::Other(e.to_string())
    }
}
