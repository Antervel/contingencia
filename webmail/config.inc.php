<?php
// Roundcube configuration of the appliance (ticket E5-03), mounted read-only
// over the file the image's entrypoint used to generate at each start. The
// values are the ones that entrypoint wrote; the appliance's own settings are
// in /var/roundcube/config/*.php, included at the end (in name order).

$config['plugins'] = ['archive', 'zipdownload'];
$config['log_driver'] = 'stdout';
$config['zipdownload_selection'] = true;
// The session encryption key of this start (webmail/start.sh), never on disk.
$config['des_key'] = trim((string) @file_get_contents('/run/roundcube/des_key'));
$config['enable_spellcheck'] = true;
$config['spellcheck_engine'] = 'pspell';
// The database file is private to www-data (the image's default was 0646).
$config['db_dsnw'] = 'sqlite:////var/roundcube/db/sqlite.db?mode=0600';
$config['db_dsnr'] = '';
$config['imap_host'] = 'localhost:143';
$config['smtp_host'] = 'localhost:587';
$config['username_domain'] = '';
$config['temp_dir'] = '/tmp/roundcube-temp';
$config['skin'] = 'elastic';
$config['request_path'] = '/';

foreach (glob('/var/roundcube/config/*.php') as $file) {
    include $file;
}
