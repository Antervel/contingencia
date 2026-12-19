// Page templates (ticket E4-10, step 2): compile-time checked askama
// templates under admin/templates/. Every page extends base.html: the
// navigation (signed in only), the messages, the footer with the version.
// No inline script and no inline style anywhere (content policy).

use askama::Template;

/// The product version shown in the footer.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A message shown above the page content. The label says the kind in
/// words, so no information is given by colour alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// `ok` or `error` (the style).
    pub kind: &'static str,
    /// `Done:` or `Error:`.
    pub label: &'static str,
    pub text: String,
}

impl Message {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            kind: "ok",
            label: "Done:",
            text: text.into(),
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            kind: "error",
            label: "Error:",
            text: text.into(),
        }
    }
}

#[derive(Template)]
#[template(path = "login.html")]
pub struct LoginPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub next: String,
    pub failed: bool,
}

#[derive(Template)]
#[template(path = "home.html")]
pub struct HomePage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
}

#[derive(Template)]
#[template(path = "setup.html")]
pub struct SetupPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
}

#[derive(Template)]
#[template(path = "error.html")]
pub struct ErrorPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub heading: &'static str,
    pub explanation: &'static str,
    /// The short error code of an unexpected failure (empty otherwise).
    pub code: String,
}

impl ErrorPage {
    pub fn not_found() -> Self {
        Self::new(
            "Not found",
            "There is no page at this address.",
            String::new(),
        )
    }

    pub fn forbidden() -> Self {
        Self::new(
            "Not allowed",
            "This request was refused. Reload the page and try again.",
            String::new(),
        )
    }

    pub fn server_error(code: String) -> Self {
        Self::new(
            "Something went wrong",
            "The request could not be completed.",
            code,
        )
    }

    pub fn too_many() -> Self {
        Self::new(
            "Busy",
            "The service is busy or the request was too large or too slow. Try again.",
            String::new(),
        )
    }

    fn new(heading: &'static str, explanation: &'static str, code: String) -> Self {
        Self {
            signed_in: false,
            csrf: String::new(),
            messages: Vec::new(),
            version: VERSION,
            heading,
            explanation,
            code,
        }
    }
}
