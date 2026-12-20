<?php
/**
 * Roundcube webmail configuration overrides for the Contingency Mail Appliance.
 *
 * Default language (ticket E5-01): the install-time variable
 * CONTINGENCY_LANGUAGE (a Roundcube language code such as en_US or es_ES).
 * Empty or unset: Roundcube follows the language the browser asks for.
 */
$language = getenv('CONTINGENCY_LANGUAGE');
if ($language !== false && $language !== '') {
    $config['language'] = $language;
}
