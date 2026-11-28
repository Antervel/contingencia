<?php
/**
 * Roundcube webmail configuration overrides for the Contingency Mail Appliance.
 *
 * Security-related behaviour (ticket E3-08, hypothesis W10: minimal hardened feature set).
 *
 * Note on content security policy / referrer policy / nosniff: Roundcube 1.7 core exposes
 * only part of this hardening (X-Frame-Options via 'x_frame_options'); the full Content-Security-
 * Policy, Referrer-Policy and X-Content-Type-Options headers are web-server level settings.
 * The Apache in the official Roundcube image is not configurable through the mounted
 * /var/roundcube/config folder, so those headers are applied by the SSL terminator (or by the
 * installer at deploy time) - recorded in E3-08 / FINDINGS-E3.md (fallback F1 if not).
 */

// Remote content: HTML messages must not load remote images/styles unless the user chooses
// to display them. 'show_images' = 0 -> never auto-load remote content; the user may opt in.
// (Roundcube default is already 0; pinned here as part of the final security set, E3-08/W10).
$config['show_images'] = 0;

// Anti-clickjacking: frame options must not allow framing by third parties.
$config['x_frame_options'] = 'sameorigin';

// Do not trust client-supplied delivery/received headers when parsing messages.
$config['http_received_header'] = false;
