<?php
/**
 * Roundcube webmail configuration overrides for the Contingency Mail Appliance.
 *
 * Message size limit (ticket E3-10, hypothesis W8: size and time limits).
 *
 * Product decision: the effective message size limit is 10 MB (final message
 * size, i.e. after MIME encoding: an attachment grows by about a third in
 * transit, so the attachment limit offered in the compose UI is the message
 * limit divided by 1.33). This matches the Postfix `message_size_limit`
 * (10240000 bytes) that the mta enforces as the final limit of the chain.
 *
 * The compose page uses this value (max_message_size / 1.33) as the attachment
 * hint shown to the user; the mta enforces the final message size limit.
 */

// Maximum message size in bytes (10 MB). The mta (Postfix) enforces the same
// value (message_size_limit = 10240000) as the final limit of the chain.
// The value comes from the install-time variable CONTINGENCY_MESSAGE_SIZE_LIMIT
// (ticket E5-01), the same one the mta uses; 10240000 when it is not set.
$config['max_message_size'] = getenv('CONTINGENCY_MESSAGE_SIZE_LIMIT') ?: '10240000';
