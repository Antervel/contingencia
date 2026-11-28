<?php
/**
 * Roundcube webmail configuration overrides for the Contingency Mail Appliance.
 *
 * Identity locking (ticket E3-06, hypothesis W6). The appliance must not let a webmail user
 * send with a From address that is not their own (PRD FR-17). The level below is the strictest
 * setting of the pinned Roundcube version (1.7.7) that still keeps a single, visible identity:
 *
 *   identities_level (Roundcube 1.7.7, documented in program/config defaults):
 *     0 - many identities with possibility to edit all params
 *     1 - many identities with possibility to edit all params but not email address
 *     2 - one identity with possibility to edit all params
 *     3 - one identity with possibility to edit all params but not email address
 *     4 - one identity with possibility to edit only signature
 *
 * Level 4 is chosen: the user has exactly one identity (address = the login address) and may
 * edit only the signature; neither the address nor the display name can be changed. The display
 * name therefore stays as auto-created at first login (the part before the "@" of the login
 * address, or empty for a bare local part) and is not user-editable.
 */

$config['identities_level'] = 4;
