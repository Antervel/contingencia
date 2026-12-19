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

/// The values of the setup form (kept on a failed submission).
#[derive(Debug, Clone, Default)]
pub struct SetupForm {
    pub code: String,
    pub public_hostname: String,
    pub main: String,
    pub dkim_selector: String,
    pub queue_lifetime_days: String,
    pub accept_any_recipient: bool,
    pub submission_rate_limit: String,
}

#[derive(Template)]
#[template(path = "setup.html")]
pub struct SetupPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub internal_domain: String,
    pub values: SetupForm,
    pub locked: bool,
    pub min_password: usize,
}

#[derive(Template)]
#[template(path = "setup_done.html")]
pub struct SetupDonePage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub ok: bool,
    pub detail: String,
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

#[derive(Template)]
#[template(path = "settings.html")]
pub struct SettingsPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    /// The version of the state the form was built from (concurrent edits).
    pub state_version: String,
    pub settings: crate::state::Settings,
    /// The selector is fixed once a domain exists.
    pub selector_fixed: bool,
    /// An apply is running now.
    pub busy: bool,
}

/// One row of the domains list.
#[derive(Debug, Clone)]
pub struct DomainRow {
    pub name: String,
    pub enabled: bool,
    pub mailboxes: usize,
    pub catch_all: bool,
    pub key_present: bool,
}

#[derive(Template)]
#[template(path = "domains.html")]
pub struct DomainsPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub rows: Vec<DomainRow>,
}

#[derive(Template)]
#[template(path = "domain.html")]
pub struct DomainPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub name: String,
    pub enabled: bool,
    pub catch_all: bool,
    pub mailboxes: usize,
    pub key_present: bool,
    pub selector: String,
    pub public_hostname: String,
    /// The DKIM record text from the renderer (dns-output/<domain>.txt).
    pub dns: String,
}

#[derive(Template)]
#[template(path = "domain_new.html")]
pub struct NewDomainPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub name: String,
    pub min_password: usize,
}

#[derive(Template)]
#[template(path = "domain_delete.html")]
pub struct DomainDeletePage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub name: String,
    pub mailboxes: usize,
    pub catch_all: bool,
}

/// The confirmation of a change: what it does and the plan summary.
#[derive(Template)]
#[template(path = "confirm.html")]
pub struct ConfirmPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub what: String,
    pub summary: String,
}

/// The result of the last apply (read from the journal).
#[derive(Template)]
#[template(path = "result.html")]
pub struct ResultPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub result: String,
    pub ok: bool,
    /// The rollback failed: the system needs a repair.
    pub repair: bool,
    /// A generated password shown once: the address and the password.
    pub reveal: Option<(String, String)>,
}

#[derive(Template)]
#[template(path = "mailboxes.html")]
pub struct MailboxesPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub domain: String,
    pub catch_all: bool,
    /// The local parts shown on this page.
    pub names: Vec<String>,
    pub total: usize,
    pub q: String,
    pub page: usize,
    pub pages: usize,
    pub min_password: usize,
}

#[derive(Template)]
#[template(path = "bulk.html")]
pub struct BulkPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub domain: String,
    /// The text area (the administrator's own text, shown back with the
    /// errors).
    pub text: String,
    pub max_lines: usize,
}

#[derive(Template)]
#[template(path = "bulk_preview.html")]
pub struct BulkPreviewPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub domain: String,
    /// The one-time preview token (the passwords stay on the server).
    pub token: String,
    pub created: Vec<String>,
    pub changed: Vec<String>,
    pub deleted: Vec<String>,
    pub unchanged: usize,
    pub summary: String,
    pub seconds: usize,
}

#[derive(Template)]
#[template(path = "status.html")]
pub struct StatusPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub conditions: Vec<super::statuspage::Condition>,
    pub checked_at: String,
    pub components: Vec<super::statuspage::Component>,
    /// The container system answered.
    pub reachable: bool,
    pub queue_text: String,
    pub applies: Vec<super::statuspage::ApplyView>,
    pub facts: Vec<(String, String)>,
}

/// The banner of every page (a fragment, no layout).
#[derive(Template)]
#[template(path = "banner.html")]
pub struct BannerFragment {
    pub count: usize,
}

#[derive(Template)]
#[template(path = "logs.html")]
pub struct LogsPage {
    pub signed_in: bool,
    pub csrf: String,
    pub messages: Vec<Message>,
    pub version: &'static str,
    pub service: String,
    pub text: String,
}
