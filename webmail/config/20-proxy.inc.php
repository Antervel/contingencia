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

// Trusted proxy: only the SSL terminator (fixed address 172.18.0.7 on the
// private network) may send forwarding headers. X-Forwarded-* headers from any
// other source are ignored by Roundcube.
// The terminator must overwrite (not append) these headers, so a client cannot
// lie about the original address - see prototype/terminator/nginx.conf.
$config['proxy_whitelist'] = ['172.18.0.7'];

// Session cookie SameSite restriction. The Secure flag itself is added by
// Roundcube from the https_check() result (which honours X-Forwarded-Proto from
// a trusted proxy when use_https is enabled, or the forwarded protocol).
$config['session_samesite'] = 'Lax';
