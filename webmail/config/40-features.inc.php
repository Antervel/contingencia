<?php
/**
 * Roundcube webmail configuration overrides for the Contingency Mail Appliance.
 *
 * Final minimal feature set (ticket E3-08, hypothesis W10: minimal hardened feature set).
 *
 * The product must offer the minimum needed to read and write mail during an outage and
 * nothing else. Every extra feature is more code, more settings and more ways to go wrong.
 */

// Final plugin list: none. (Roundcube default is already an empty list; pinned here as the
// final state. Password change, sieve, vacation/auto-reply, forwarding, encryption, mail
// fetch etc. all live in plugins; with an empty list none of them are available. The
// administrator sets passwords in the admin service state, not in webmail - PRD FR-8/FR-9.)
$config['plugins'] = [];

// Spell check: built-in/off. The public Roundcube spell-check service is not used; no
// local spell-check engine is installed in the image, so spell check stays off.
$config['enable_spellcheck'] = false;
$config['spellcheck_before_send'] = false;

// Product information: login screen shows the product name only, version hidden (E3-03
// already set display_product_info = 1 in 30-login.inc.php; pinned here as final).
$config['display_product_info'] = 1;
