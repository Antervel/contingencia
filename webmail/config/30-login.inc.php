<?php
/**
 * Roundcube webmail configuration overrides for the Contingency Mail Appliance.
 *
 * Login-related behaviour: session limits and login throttling (ticket E3-03, hypothesis
 * W2). Later tickets may adjust these values (E3-08 hardening records the final set).
 */

// Session lifetime in minutes. Roundcube default is 10 (minutes) - too short for a
// webmail user; set a reasonable value for the appliance (owner to confirm in E3-13).
$config['session_lifetime'] = 60 * 24; // 24 hours

// Brute-force protection: maximum failed logon attempts per minute (Roundcube default: 3).
// Applied in front of the IMAP authentication; the observed behaviour is verified in E3-03.
$config['login_rate_limit'] = 3;

// Login page: show the product name on the login screen but hide the version number
// (display_product_info: 1 = product name only, 2 = product name + version, 0 = neither).
// A visible version helps attackers; the page must still be recognizable (E3-12).
$config['display_product_info'] = 1;
