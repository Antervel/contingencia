// Service identification (Epic 4, ticket E4-05, part A).
//
// Services are identified by the known Compose service names
// (mta, imap, dkim, webmail, admin). Operations that are not valid for a
// service are rejected (ticket E4-05, step 2).

/// The known Compose services.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Service {
    Mta,
    Imap,
    Dkim,
    Webmail,
    Admin,
}

impl Service {
    /// Parse a service name (the Compose service name).
    pub fn parse(value: &str) -> Option<Service> {
        match value {
            "mta" => Some(Service::Mta),
            "imap" => Some(Service::Imap),
            "dkim" => Some(Service::Dkim),
            "webmail" => Some(Service::Webmail),
            "admin" => Some(Service::Admin),
            _ => None,
        }
    }

    /// The service name.
    pub fn name(self) -> &'static str {
        match self {
            Service::Mta => "mta",
            Service::Imap => "imap",
            Service::Dkim => "dkim",
            Service::Webmail => "webmail",
            Service::Admin => "admin",
        }
    }

    /// Whether a command may be run in this service (ticket E4-05,
    /// step 2: no command at all for `webmail`, and `admin` is for
    /// inspection only).
    pub fn allows_run_command(self) -> bool {
        !matches!(self, Service::Webmail | Service::Admin)
    }

    /// Whether a restart is allowed in this service. Only `admin`
    /// (inspection only) does not allow a restart.
    pub fn allows_restart(self) -> bool {
        !matches!(self, Service::Admin)
    }

    /// Whether inspection (health and state) is allowed in this
    /// service. All services allow inspection.
    pub fn allows_inspect(self) -> bool {
        true
    }

    /// Whether logs may be read in this service. Not for `webmail`
    /// (only restart and inspection are allowed for `webmail`) and
    /// not for `admin`.
    pub fn allows_read_logs(self) -> bool {
        !matches!(self, Service::Webmail | Service::Admin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_known_names() {
        assert_eq!(Service::parse("mta"), Some(Service::Mta));
        assert_eq!(Service::parse("imap"), Some(Service::Imap));
        assert_eq!(Service::parse("dkim"), Some(Service::Dkim));
        assert_eq!(Service::parse("webmail"), Some(Service::Webmail));
        assert_eq!(Service::parse("admin"), Some(Service::Admin));
        assert_eq!(Service::parse("bogus"), None);
    }

    #[test]
    fn operation_permissions() {
        for service in [
            Service::Mta,
            Service::Imap,
            Service::Dkim,
            Service::Webmail,
            Service::Admin,
        ] {
            assert!(
                service.allows_inspect(),
                "{} must allow inspection",
                service.name()
            );
        }
        assert!(Service::Mta.allows_run_command());
        assert!(Service::Imap.allows_run_command());
        assert!(Service::Dkim.allows_run_command());
        assert!(!Service::Webmail.allows_run_command());
        assert!(!Service::Admin.allows_run_command());
        assert!(Service::Mta.allows_restart());
        assert!(Service::Imap.allows_restart());
        assert!(Service::Dkim.allows_restart());
        assert!(Service::Webmail.allows_restart());
        assert!(!Service::Admin.allows_restart());
        assert!(Service::Mta.allows_read_logs());
        assert!(Service::Imap.allows_read_logs());
        assert!(Service::Dkim.allows_read_logs());
        assert!(!Service::Webmail.allows_read_logs());
        assert!(!Service::Admin.allows_read_logs());
    }
}
