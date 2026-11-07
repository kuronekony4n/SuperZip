//! Error type shared by the whole application.

use std::fmt;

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
