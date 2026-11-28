<?php
/**
 * Roundcube webmail configuration overrides for the Contingency Mail Appliance.
 *
 * The official Roundcube image (roundcube/roundcubemail, Apache variant) generates a
 * base configuration at startup from environment variables (see /docker-entrypoint.sh)
 * and then includes every PHP file of this folder (/var/roundcube/config inside the
 * container, mounted read-only from webmail/config/). Files are included in filename
 * order, so a later file overrides the values of the generated config and of earlier
 * files. This is the file where the connection settings live; security-relevant behaviour
 * (trusted proxy, secure cookies, ...) is added in later numbered files (20-*, ...).
 *
 * The appliance sends nothing through sendmail: every outbound message goes through the
 * submission service of the mta (port 587), authenticated, and is DKIM-signed there.
 */

// IMAP: mailbox server on the private network. Plain HTTP on this hop is accepted by
// design (the TLS decision for the internal hop is taken in a later ticket).
// No "ssl://" prefix and port 143 -> implicit plain text IMAP on the private network hop.
// Acceptable here: the hop is inside the private Docker network (RFC1918), where TLS is
// not required by the design; the external TLS terminator covers user-facing traffic.
$config['imap_host'] = 'imap';
$config['imap_port'] = 143;

// SMTP: submission service on the private network (mta, port 587). Outbound mail goes
// through submission and is signed there; the web server never sends mail itself.
$config['smtp_host'] = 'mta';
$config['smtp_port'] = 587;
// Authentication: the user's own credentials (from the login) are used for submission;
// Roundcube substitutes the login username ('%u') and the user's password ('%p').
$config['smtp_user'] = '%u';
$config['smtp_pass'] = '%p';

// Login with the full address: the user types a@something.com and the application passes
// it unchanged (no domain suffixing). The username_domain setting must stay empty (the
// default); the full-address behaviour is proved in ticket E3-03.
//
// No automatic domain suffixing: leave it empty so the typed address is the IMAP login.
$config['username_domain'] = '';

// Login name handling: Roundcube lowercases the full login (local part + domain, value 2)
// before passing it to the IMAP server. Our mailbox names are lowercase and Dovecot treats
// user names case-insensitively, so "Alice@Client.Test" must resolve to alice@client.test.
// The value is set explicitly; the actual behaviour is proved in ticket E3-03.
$config['login_lc'] = 2;
