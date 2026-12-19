//! Error type used by the converters and the user-facing error mapping.

#[derive(Debug)]
pub enum AppError {
    /// A message written for the user.
    User(String),
    /// An internal error that is mapped to a general message.
    Other(String),
}

impl AppError {
    pub fn user(message: impl Into<String>) -> Self {
        Self::User(message.into())
    }

    pub fn other(message: impl Into<String>) -> Self {
        Self::Other(message.into())
    }
}

impl From<std::io::Error> for AppError {
    fn from(error: std::io::Error) -> Self {
        Self::Other(error.to_string())
    }
}

/// Maps an error to the short German message that the UI shows.
pub fn friendly_error(error: AppError) -> String {
    match error {
        AppError::User(message) => message,
        AppError::Other(message) => {
            let lower = message.to_lowercase();
            if lower.contains("password") {
                "Das PDF ist passwortgeschützt. Entferne den Schutz und versuche es erneut.".to_string()
            } else if lower.contains("enoent") || lower.contains("no such file") {
                "Die Datei wurde nicht gefunden. Wurde sie verschoben oder umbenannt?".to_string()
            } else if lower.contains("eacces")
                || lower.contains("eperm")
                || lower.contains("permission denied")
            {
                "Auf die Datei konnte nicht zugegriffen werden. Prüfe, ob sie in einem anderen Programm geöffnet ist.".to_string()
            } else {
                "Die Datei konnte nicht umgewandelt werden. Möglicherweise ist sie beschädigt oder hat ein nicht unterstütztes Profil.".to_string()
            }
        }
    }
}
