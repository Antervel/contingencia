<?php
/**
 * Roundcube webmail configuration overrides for the Contingency Mail Appliance.
 *
 * The webmail is only served through the external SSL terminator (see the
 * `terminator` service in the "test" compose profile and
 * prototype/terminator/nginx.conf). The terminator terminates TLS and forwards
 * plain HTTP to the webmail container on port 80, adding the forwarding headers
 * (X-Forwarded-Proto / X-Forwarded-For / X-Real-IP). From the point of view of
 * Roundcube every request then arrives as plain HTTP and must be told that the
 * original connection was HTTPS.
 *
 * Configured in ticket E3-02 (hypothesis W3).
 */

// Trusted proxy: only the SSL terminator may send forwarding headers.
// X-Forwarded-* headers from any other source are ignored by Roundcube.
// The terminator is given by name or address in CONTINGENCY_TRUSTED_PROXY
// (default: the test `terminator` service) and resolved to its address here,
// because the private network has no fixed subnet. A name that does not
// resolve stays as it is and matches no client, so no proxy is trusted.
// The name is looked up only for a request that carries forwarding headers: this
// file runs on every request, and the lookup of a name that does not exist
// (the test terminator not started) takes seconds. Without those headers the
// list has nothing to decide.
// The terminator must overwrite (not append) these headers, so a client cannot
// lie about the original address - see prototype/terminator/nginx.conf.
// These are the headers Roundcube 1.7 reads (rcube_utils.php).
$forwarded = false;
foreach (['PROTO', 'PORT', 'HOST', 'FOR'] as $header) {
    $forwarded = $forwarded || !empty($_SERVER['HTTP_X_FORWARDED_' . $header]);
}
$forwarded = $forwarded || !empty($_SERVER['HTTP_X_REAL_IP']);
$config['proxy_whitelist'] = $forwarded
    ? [gethostbyname(getenv('CONTINGENCY_TRUSTED_PROXY') ?: 'terminator')]
    : [];

// Session cookie SameSite restriction. The Secure flag itself is added by
// Roundcube from the https_check() result (which honours X-Forwarded-Proto from
// a trusted proxy when use_https is enabled, or the forwarded protocol).
$config['session_samesite'] = 'Lax';
