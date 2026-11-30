// State model and validation (Epic 4, ticket E4-02): the in-memory model of the
// appliance state (settings + mail state), the validation rules for every field,
// and the safe reading/writing of the plain-text state files (settings.toml,
// mail.toml). Pure functions only; no I/O goes through here directly.

// The state model arrives in E4-02.
