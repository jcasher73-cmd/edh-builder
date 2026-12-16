<?php
// EDH Builder's server: accounts and saved decks, for the web app at
// https://mtgjim.com/edh/. One file, called as api/?a=<action>.
//
// Settings (database login, Discord and Google app keys) are in
// ~/edh-config.php, outside the website folder, so the web server never
// serves them and publishing the app never replaces them.
//
// Signing in: email + password, Discord or Google. Either way the browser
// gets an HttpOnly session cookie (only its SHA-256 is stored). Requests that
// change anything must carry the header "X-EDH: 1", which a form or link on
// another site can't add, so another site can't act as a signed-in user.
//
// Suggestions and issue reports are saved in the database first, then
// emailed to the site's owner (`admin_email` in the settings), so a lost
// email loses nothing. The owner, signed in with that email, reads them all
// in the app's Feedback inbox.
//
// Decks are stored as the app's own JSON, one per commander per user (the
// same as the browser keeps them), with the time the app saved it, so the
// newer copy wins. A deck can get a public id: anyone with the link sees its
// current version.

declare(strict_types=1);

const SESSION_COOKIE = 'edh_session';
const SESSION_DAYS = 90;
const MAX_DECK_BYTES = 400000;
const MAX_DECKS = 500;

/// The settings file: in the home folder, found by walking up from here
/// (edh/api -> edh -> the site folder -> public_html -> home).
function load_config(): array
{
    for ($dir = __DIR__; strlen($dir) > 1; $dir = dirname($dir)) {
        if (is_file($dir . '/edh-config.php')) {
            return require $dir . '/edh-config.php';
        }
    }
    http_response_code(500);
    exit('EDH Builder: the server settings file is missing.');
}

$config = load_config();

function cfg(string $k): string
{
    global $config;
    return (string)($config[$k] ?? '');
}

function db(): PDO
{
    static $pdo = null;
    if ($pdo === null) {
        $pdo = new PDO(
            'mysql:host=localhost;dbname=' . cfg('db_name') . ';charset=utf8mb4',
            cfg('db_user'),
            cfg('db_pass'),
            [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION, PDO::ATTR_DEFAULT_FETCH_MODE => PDO::FETCH_ASSOC]
        );
        make_tables($pdo);
    }
    return $pdo;
}

function make_tables(PDO $db): void
{
    $db->exec("CREATE TABLE IF NOT EXISTS users (
        id INT AUTO_INCREMENT PRIMARY KEY,
        email VARCHAR(190) NULL UNIQUE,
        password_hash VARCHAR(255) NULL,
        name VARCHAR(64) NOT NULL,
        created_at DATETIME NOT NULL
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4");
    $db->exec("CREATE TABLE IF NOT EXISTS identities (
        provider VARCHAR(16) NOT NULL,
        subject VARCHAR(64) NOT NULL,
        user_id INT NOT NULL,
        PRIMARY KEY (provider, subject),
        INDEX (user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4");
    $db->exec("CREATE TABLE IF NOT EXISTS sessions (
        token_hash CHAR(64) PRIMARY KEY,
        user_id INT NOT NULL,
        expires_at DATETIME NOT NULL,
        INDEX (user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4");
    $db->exec("CREATE TABLE IF NOT EXISTS decks (
        user_id INT NOT NULL,
        slug VARCHAR(190) NOT NULL,
        commander_name VARCHAR(190) NOT NULL,
        cards INT NOT NULL,
        saved_at BIGINT NOT NULL,
        data MEDIUMTEXT NOT NULL,
        public_id CHAR(12) NULL UNIQUE,
        PRIMARY KEY (user_id, slug)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4");
    $db->exec("CREATE TABLE IF NOT EXISTS resets (
        token_hash CHAR(64) PRIMARY KEY,
        user_id INT NOT NULL,
        expires_at DATETIME NOT NULL
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4");
    $db->exec("CREATE TABLE IF NOT EXISTS feedback (
        id INT AUTO_INCREMENT PRIMARY KEY,
        kind VARCHAR(16) NOT NULL,
        message TEXT NOT NULL,
        contact VARCHAR(190) NULL,
        user_id INT NULL,
        user_name VARCHAR(64) NULL,
        context VARCHAR(500) NULL,
        created_at DATETIME NOT NULL,
        done TINYINT NOT NULL DEFAULT 0,
        emailed TINYINT NOT NULL DEFAULT 0
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4");
    // Profile pictures: a small PNG each (the app crops and shrinks it to
    // 128 x 128 first), in a table of their own so `users` is untouched.
    $db->exec("CREATE TABLE IF NOT EXISTS avatars (
        user_id INT PRIMARY KEY,
        png MEDIUMBLOB NOT NULL,
        updated_at DATETIME NOT NULL
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4");
    $db->exec("CREATE TABLE IF NOT EXISTS attempts (
        kind VARCHAR(16) NOT NULL,
        key_hash CHAR(64) NOT NULL,
        at DATETIME NOT NULL,
        INDEX (kind, key_hash, at)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4");
}

// ---------------------------------------------------------------- replies

function reply(array $body, int $status = 200): never
{
    http_response_code($status);
    header('Content-Type: application/json; charset=utf-8');
    header('Cache-Control: no-store');
    echo json_encode($body, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE);
    exit;
}

function fail(string $message, int $status = 400): never
{
    reply(['error' => $message], $status);
}

/// Back to the app after a Discord or Google sign-in, with what happened
/// in the address's # part (the app reads it and clears it).
function back_to_app(string $hash): never
{
    header('Location: ' . cfg('site') . '#' . $hash);
    exit;
}

function input(): array
{
    $raw = file_get_contents('php://input');
    $data = json_decode($raw === false ? '' : $raw, true);
    return is_array($data) ? $data : [];
}

function str_in(array $in, string $k): string
{
    return isset($in[$k]) && is_string($in[$k]) ? trim($in[$k]) : '';
}

function random_token(int $bytes = 32): string
{
    return rtrim(strtr(base64_encode(random_bytes($bytes)), '+/', '-_'), '=');
}

function now(): string
{
    return gmdate('Y-m-d H:i:s');
}

function client_ip(): string
{
    return (string)($_SERVER['REMOTE_ADDR'] ?? '');
}

// ---------------------------------------------------------------- limits

/// Records an attempt and refuses once there have been `$max` of this kind
/// for this key in the last `$minutes`.
function limit(string $kind, string $key, int $max, int $minutes): void
{
    $db = db();
    $h = hash('sha256', $key);
    $db->prepare('DELETE FROM attempts WHERE at < ?')->execute([gmdate('Y-m-d H:i:s', time() - 86400)]);
    $q = $db->prepare('SELECT COUNT(*) FROM attempts WHERE kind = ? AND key_hash = ? AND at > ?');
    $q->execute([$kind, $h, gmdate('Y-m-d H:i:s', time() - $minutes * 60)]);
    if ((int)$q->fetchColumn() >= $max) {
        fail('Too many tries. Wait a few minutes and try again.', 429);
    }
    $db->prepare('INSERT INTO attempts (kind, key_hash, at) VALUES (?, ?, ?)')->execute([$kind, $h, now()]);
}

// ---------------------------------------------------------------- sessions

function set_cookie(string $name, string $value, int $expires): void
{
    // The app's folder ("/edh/" for /edh/api/index.php), so the cookie goes
    // only to this app, wherever it's installed.
    $path = rtrim(dirname(dirname((string)$_SERVER['SCRIPT_NAME'])), '/') . '/';
    setcookie($name, $value, [
        'expires' => $expires,
        'path' => $path,
        'secure' => true,
        'httponly' => true,
        'samesite' => 'Lax',
    ]);
}

function start_session(int $user_id): void
{
    $token = random_token();
    $expires = time() + SESSION_DAYS * 86400;
    db()->prepare('INSERT INTO sessions (token_hash, user_id, expires_at) VALUES (?, ?, ?)')
        ->execute([hash('sha256', $token), $user_id, gmdate('Y-m-d H:i:s', $expires)]);
    set_cookie(SESSION_COOKIE, $token, $expires);
}

/// The signed-in user, or null.
function current_user(): ?array
{
    $token = $_COOKIE[SESSION_COOKIE] ?? '';
    if (!is_string($token) || $token === '') {
        return null;
    }
    $q = db()->prepare('SELECT u.* FROM sessions s JOIN users u ON u.id = s.user_id
                        WHERE s.token_hash = ? AND s.expires_at > ?');
    $q->execute([hash('sha256', $token), now()]);
    $u = $q->fetch();
    return $u ?: null;
}

function require_user(): array
{
    $u = current_user();
    if (!$u) {
        fail('Not signed in.', 401);
    }
    return $u;
}

function user_reply(array $u): array
{
    $q = db()->prepare('SELECT provider FROM identities WHERE user_id = ?');
    $q->execute([$u['id']]);
    $via = array_column($q->fetchAll(), 'provider');
    if ($u['password_hash'] !== null) {
        $via[] = 'email';
    }
    $q = db()->prepare('SELECT png FROM avatars WHERE user_id = ?');
    $q->execute([$u['id']]);
    $png = $q->fetchColumn();
    return [
        'name' => $u['name'],
        'email' => $u['email'],
        'via' => $via,
        'admin' => is_admin($u),
        'avatar' => $png === false ? null : base64_encode($png),
    ];
}

/// Sets the profile picture (`png`: base64 of a PNG of at most 256 x 256),
/// or with `png` null removes it. Replies with the account as it now is.
function avatar_put(): never
{
    $u = require_user();
    $in = input();
    limit('avatar', (string)$u['id'], 30, 60);
    $png = $in['png'] ?? null;
    if ($png === null) {
        db()->prepare('DELETE FROM avatars WHERE user_id = ?')->execute([$u['id']]);
        reply(['user' => user_reply($u)]);
    }
    if (!is_string($png) || strlen($png) > 300000) {
        fail('That picture is too big.');
    }
    $bytes = base64_decode($png, true);
    $size = $bytes === false ? false : @getimagesizefromstring($bytes);
    if ($size === false || $size[2] !== IMAGETYPE_PNG || $size[0] > 256 || $size[1] > 256) {
        fail('That picture couldn\'t be used.');
    }
    db()->prepare('REPLACE INTO avatars (user_id, png, updated_at) VALUES (?, ?, ?)')->execute([$u['id'], $bytes, now()]);
    reply(['user' => user_reply($u)]);
}

function providers(): array
{
    $p = ['email'];
    foreach (['discord', 'google'] as $name) {
        if (cfg($name . '_id') !== '' && cfg($name . '_secret') !== '') {
            $p[] = $name;
        }
    }
    return $p;
}

// ---------------------------------------------------------------- email + password

function valid_email(string $email): bool
{
    return strlen($email) <= 190 && filter_var($email, FILTER_VALIDATE_EMAIL) !== false;
}

function check_password(string $pw): void
{
    if (strlen($pw) < 8) {
        fail('Use a password of at least 8 characters.');
    }
    if (strlen($pw) > 200) {
        fail('That password is too long.');
    }
}

function signup(): void
{
    $in = input();
    $email = strtolower(str_in($in, 'email'));
    $name = str_in($in, 'name');
    $pw = isset($in['password']) && is_string($in['password']) ? $in['password'] : '';
    limit('signup', client_ip(), 10, 60);
    if (!valid_email($email)) {
        fail('That email address doesn\'t look right.');
    }
    if ($name === '') {
        $name = explode('@', $email)[0];
    }
    $name = mb_substr($name, 0, 64);
    check_password($pw);
    $db = db();
    $q = $db->prepare('SELECT id, password_hash FROM users WHERE email = ?');
    $q->execute([$email]);
    $existing = $q->fetch();
    if ($existing) {
        $how = $existing['password_hash'] === null
            ? 'Sign in with Discord or Google, as you did before (or use "Forgot password" to add a password).'
            : 'Sign in instead, or use "Forgot password".';
        fail('There\'s already an account for that email. ' . $how, 409);
    }
    $db->prepare('INSERT INTO users (email, password_hash, name, created_at) VALUES (?, ?, ?, ?)')
        ->execute([$email, password_hash($pw, PASSWORD_DEFAULT), $name, now()]);
    $id = (int)$db->lastInsertId();
    start_session($id);
    reply(['user' => user_reply(['id' => $id, 'name' => $name, 'email' => $email, 'password_hash' => 'x'])]);
}

function login(): void
{
    $in = input();
    $email = strtolower(str_in($in, 'email'));
    $pw = isset($in['password']) && is_string($in['password']) ? $in['password'] : '';
    limit('login-ip', client_ip(), 30, 15);
    limit('login', $email, 10, 15);
    $q = db()->prepare('SELECT * FROM users WHERE email = ?');
    $q->execute([$email]);
    $u = $q->fetch();
    if (!$u || $u['password_hash'] === null || !password_verify($pw, $u['password_hash'])) {
        fail('Wrong email or password.', 401);
    }
    if (password_needs_rehash($u['password_hash'], PASSWORD_DEFAULT)) {
        db()->prepare('UPDATE users SET password_hash = ? WHERE id = ?')
            ->execute([password_hash($pw, PASSWORD_DEFAULT), $u['id']]);
    }
    start_session((int)$u['id']);
    reply(['user' => user_reply($u)]);
}

function logout(): void
{
    $token = $_COOKIE[SESSION_COOKIE] ?? '';
    if (is_string($token) && $token !== '') {
        db()->prepare('DELETE FROM sessions WHERE token_hash = ?')->execute([hash('sha256', $token)]);
    }
    set_cookie(SESSION_COOKIE, '', time() - 3600);
    reply(['ok' => true]);
}

/// Sends a plain-text email from `mail_from`. Sent AS that address too (the
/// envelope sender, -f), not as the hosting account: then mtgjim.com's SPF
/// record and DKIM signature both match the From line, which Yahoo and
/// Gmail check. Whether the mail system took it.
function send_mail(string $to, string $subject, string $body, string $reply_to = ''): bool
{
    $from = cfg('mail_from');
    $headers = "From: $from\r\nContent-Type: text/plain; charset=utf-8";
    if ($reply_to !== '' && valid_email($reply_to)) {
        $headers .= "\r\nReply-To: $reply_to";
    }
    preg_match('/<([^>]+)>/', $from, $m);
    $sender = $m[1] ?? $from;
    return mail($to, $subject, $body, $headers, '-f' . $sender);
}

/// Emails a link to choose a new password. Says the same whether or not
/// the address has an account, so it can't be used to find out who does.
function forgot(): void
{
    $email = strtolower(str_in(input(), 'email'));
    limit('forgot-ip', client_ip(), 10, 60);
    limit('forgot', $email, 3, 60);
    $q = db()->prepare('SELECT id FROM users WHERE email = ?');
    $q->execute([$email]);
    $id = $q->fetchColumn();
    if ($id !== false) {
        $token = random_token();
        db()->prepare('INSERT INTO resets (token_hash, user_id, expires_at) VALUES (?, ?, ?)')
            ->execute([hash('sha256', $token), $id, gmdate('Y-m-d H:i:s', time() + 3600)]);
        $link = cfg('site') . '#reset=' . $token;
        $body = "Someone (hopefully you) asked to set a new password for EDH Builder.\r\n\r\n"
            . "Choose a new password here (the link works for one hour):\r\n$link\r\n\r\n"
            . "If it wasn't you, ignore this email; your password hasn't changed.\r\n";
        send_mail($email, 'EDH Builder: choose a new password', $body);
    }
    reply(['ok' => true]);
}

function reset_password(): void
{
    $in = input();
    $token = str_in($in, 'token');
    $pw = isset($in['password']) && is_string($in['password']) ? $in['password'] : '';
    limit('reset-ip', client_ip(), 20, 60);
    check_password($pw);
    $db = db();
    $q = $db->prepare('SELECT user_id FROM resets WHERE token_hash = ? AND expires_at > ?');
    $q->execute([hash('sha256', $token), now()]);
    $id = $q->fetchColumn();
    if ($id === false) {
        fail('That link has expired or was already used. Ask for a new one.', 400);
    }
    $db->prepare('DELETE FROM resets WHERE user_id = ?')->execute([$id]);
    $db->prepare('UPDATE users SET password_hash = ? WHERE id = ?')->execute([password_hash($pw, PASSWORD_DEFAULT), $id]);
    // Signed out everywhere else: whoever had the old password is out.
    $db->prepare('DELETE FROM sessions WHERE user_id = ?')->execute([$id]);
    start_session((int)$id);
    $q = $db->prepare('SELECT * FROM users WHERE id = ?');
    $q->execute([$id]);
    reply(['user' => user_reply($q->fetch())]);
}

// ---------------------------------------------------------------- Discord and Google

function oauth_settings(string $p): array
{
    if ($p === 'discord') {
        return [
            'auth' => 'https://discord.com/oauth2/authorize',
            'token' => 'https://discord.com/api/oauth2/token',
            'scope' => 'identify email',
        ];
    }
    if ($p === 'google') {
        return [
            'auth' => 'https://accounts.google.com/o/oauth2/v2/auth',
            'token' => 'https://oauth2.googleapis.com/token',
            'scope' => 'openid email profile',
        ];
    }
    fail('Unknown sign-in provider.');
}

function redirect_uri(string $p): string
{
    return cfg('site') . 'api/?a=oauth_done&p=' . $p;
}

function oauth_start(): void
{
    $p = (string)($_GET['p'] ?? '');
    $s = oauth_settings($p);
    if (!in_array($p, providers(), true)) {
        back_to_app('signin-error=' . rawurlencode(ucfirst($p) . ' sign-in isn\'t set up yet.'));
    }
    $state = random_token(24);
    set_cookie('edh_oauth', $state, time() + 600);
    $q = http_build_query([
        'client_id' => cfg($p . '_id'),
        'redirect_uri' => redirect_uri($p),
        'response_type' => 'code',
        'scope' => $s['scope'],
        'state' => $state,
        'prompt' => $p === 'google' ? 'select_account' : 'none',
    ]);
    header('Location: ' . $s['auth'] . '?' . $q);
    exit;
}

function http_post_form(string $url, array $fields): ?array
{
    $ch = curl_init($url);
    curl_setopt_array($ch, [
        CURLOPT_POST => true,
        CURLOPT_POSTFIELDS => http_build_query($fields),
        CURLOPT_RETURNTRANSFER => true,
        CURLOPT_TIMEOUT => 15,
        CURLOPT_HTTPHEADER => ['Accept: application/json', 'Content-Type: application/x-www-form-urlencoded'],
    ]);
    $body = curl_exec($ch);
    curl_close($ch);
    $data = is_string($body) ? json_decode($body, true) : null;
    return is_array($data) ? $data : null;
}

function http_get_json(string $url, string $bearer): ?array
{
    $ch = curl_init($url);
    curl_setopt_array($ch, [
        CURLOPT_RETURNTRANSFER => true,
        CURLOPT_TIMEOUT => 15,
        CURLOPT_HTTPHEADER => ['Accept: application/json', 'Authorization: Bearer ' . $bearer],
    ]);
    $body = curl_exec($ch);
    curl_close($ch);
    $data = is_string($body) ? json_decode($body, true) : null;
    return is_array($data) ? $data : null;
}

/// Discord or Google sends the browser back here with a one-time code; swap
/// it for who they are, then sign them in (making the account the first
/// time). A verified email that already has an account joins that account.
function oauth_done(): void
{
    $p = (string)($_GET['p'] ?? '');
    $s = oauth_settings($p);
    $state = (string)($_GET['state'] ?? '');
    $expected = (string)($_COOKIE['edh_oauth'] ?? '');
    set_cookie('edh_oauth', '', time() - 3600);
    if ($expected === '' || !hash_equals($expected, $state)) {
        back_to_app('signin-error=' . rawurlencode('Sign-in took too long or came from elsewhere. Try again.'));
    }
    if (isset($_GET['error'])) {
        back_to_app('signin-error=' . rawurlencode('Sign-in was cancelled.'));
    }
    $token = http_post_form($s['token'], [
        'client_id' => cfg($p . '_id'),
        'client_secret' => cfg($p . '_secret'),
        'grant_type' => 'authorization_code',
        'code' => (string)($_GET['code'] ?? ''),
        'redirect_uri' => redirect_uri($p),
    ]);
    $access = is_array($token) && isset($token['access_token']) ? (string)$token['access_token'] : '';
    if ($access === '') {
        back_to_app('signin-error=' . rawurlencode(ucfirst($p) . ' didn\'t confirm the sign-in. Try again.'));
    }
    if ($p === 'discord') {
        $me = http_get_json('https://discord.com/api/users/@me', $access);
        $subject = (string)($me['id'] ?? '');
        $name = (string)($me['global_name'] ?? $me['username'] ?? '');
        $email = !empty($me['verified']) ? strtolower((string)($me['email'] ?? '')) : '';
    } else {
        $me = http_get_json('https://openidconnect.googleapis.com/v1/userinfo', $access);
        $subject = (string)($me['sub'] ?? '');
        $name = (string)($me['name'] ?? '');
        $email = !empty($me['email_verified']) ? strtolower((string)($me['email'] ?? '')) : '';
    }
    if ($subject === '') {
        back_to_app('signin-error=' . rawurlencode('Couldn\'t read your ' . ucfirst($p) . ' account. Try again.'));
    }
    $db = db();
    $q = $db->prepare('SELECT user_id FROM identities WHERE provider = ? AND subject = ?');
    $q->execute([$p, $subject]);
    $id = $q->fetchColumn();
    if ($id === false) {
        // The signed-in user adding a second way in, or a known email.
        $u = current_user();
        if ($u) {
            $id = $u['id'];
        } elseif ($email !== '' && valid_email($email)) {
            $q = $db->prepare('SELECT id FROM users WHERE email = ?');
            $q->execute([$email]);
            $id = $q->fetchColumn();
        }
        if ($id === false || $id === null) {
            $db->prepare('INSERT INTO users (email, password_hash, name, created_at) VALUES (?, NULL, ?, ?)')
                ->execute([$email !== '' && valid_email($email) ? $email : null, mb_substr($name !== '' ? $name : ucfirst($p) . ' user', 0, 64), now()]);
            $id = $db->lastInsertId();
        }
        $db->prepare('INSERT INTO identities (provider, subject, user_id) VALUES (?, ?, ?)')->execute([$p, $subject, $id]);
    }
    start_session((int)$id);
    back_to_app('signed-in');
}

// ---------------------------------------------------------------- decks

function valid_slug(string $slug): bool
{
    return $slug !== '' && strlen($slug) <= 190 && preg_match('/^[a-z0-9-]+$/', $slug) === 1;
}

function deck_list(): void
{
    $u = require_user();
    $q = db()->prepare('SELECT slug, commander_name, cards, saved_at, public_id FROM decks WHERE user_id = ? ORDER BY saved_at DESC');
    $q->execute([$u['id']]);
    $decks = array_map(fn($d) => [
        'slug' => $d['slug'],
        'commander_name' => $d['commander_name'],
        'cards' => (int)$d['cards'],
        'saved_at' => (int)$d['saved_at'],
        'public_id' => $d['public_id'],
    ], $q->fetchAll());
    reply(['decks' => $decks]);
}

function deck_get(): void
{
    $u = require_user();
    $slug = (string)($_GET['slug'] ?? '');
    $q = db()->prepare('SELECT data, saved_at, public_id FROM decks WHERE user_id = ? AND slug = ?');
    $q->execute([$u['id'], $slug]);
    $d = $q->fetch();
    if (!$d) {
        reply(['deck' => null]);
    }
    reply(['deck' => json_decode($d['data']), 'saved_at' => (int)$d['saved_at'], 'public_id' => $d['public_id']]);
}

/// Saves a deck unless the server already has a newer copy (saved later
/// from another device); either way the reply says which copy is kept.
function deck_put(): void
{
    $u = require_user();
    $in = input();
    $slug = str_in($in, 'slug');
    $deck = $in['deck'] ?? null;
    $saved_at = isset($in['saved_at']) && is_int($in['saved_at']) ? $in['saved_at'] : 0;
    if (!valid_slug($slug) || !is_array($deck) || !isset($deck['commander_name']) || !is_string($deck['commander_name'])) {
        fail('That isn\'t a deck.');
    }
    $data = json_encode($deck, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE);
    if ($data === false || strlen($data) > MAX_DECK_BYTES) {
        fail('That deck is too big to save.');
    }
    // Each card counts its copies (Relentless Rats, Nazgûl); no "copies" = 1.
    $cards = 1;
    foreach ((array)($deck['cards'] ?? []) as $c) {
        $n = is_array($c) ? ($c['copies'] ?? 1) : 1;
        $cards += is_int($n) && $n > 0 ? $n : 1;
    }
    foreach ((array)($deck['basics'] ?? []) as $n) {
        $cards += is_int($n) ? $n : 0;
    }
    $db = db();
    $q = $db->prepare('SELECT saved_at FROM decks WHERE user_id = ? AND slug = ?');
    $q->execute([$u['id'], $slug]);
    $have = $q->fetchColumn();
    if ($have !== false && (int)$have > $saved_at) {
        reply(['kept' => 'server', 'saved_at' => (int)$have]);
    }
    if ($have === false) {
        $n = $db->prepare('SELECT COUNT(*) FROM decks WHERE user_id = ?');
        $n->execute([$u['id']]);
        if ((int)$n->fetchColumn() >= MAX_DECKS) {
            fail('You have ' . MAX_DECKS . ' decks saved, the most there is room for. Delete one first.');
        }
        $db->prepare('INSERT INTO decks (user_id, slug, commander_name, cards, saved_at, data) VALUES (?, ?, ?, ?, ?, ?)')
            ->execute([$u['id'], $slug, mb_substr($deck['commander_name'], 0, 190), $cards, $saved_at, $data]);
    } else {
        $db->prepare('UPDATE decks SET commander_name = ?, cards = ?, saved_at = ?, data = ? WHERE user_id = ? AND slug = ?')
            ->execute([mb_substr($deck['commander_name'], 0, 190), $cards, $saved_at, $data, $u['id'], $slug]);
    }
    reply(['kept' => 'yours', 'saved_at' => $saved_at]);
}

function deck_delete(): void
{
    $u = require_user();
    $slug = str_in(input(), 'slug');
    db()->prepare('DELETE FROM decks WHERE user_id = ? AND slug = ?')->execute([$u['id'], $slug]);
    reply(['ok' => true]);
}

/// Turns a deck's public link on (a new id) or off.
function deck_public(): void
{
    $u = require_user();
    $in = input();
    $slug = str_in($in, 'slug');
    $on = !empty($in['on']);
    $db = db();
    $public_id = null;
    if ($on) {
        $q = $db->prepare('SELECT public_id FROM decks WHERE user_id = ? AND slug = ?');
        $q->execute([$u['id'], $slug]);
        $public_id = $q->fetchColumn();
        if ($public_id === false) {
            fail('Save the deck to your account first.', 404);
        }
        if ($public_id === null) {
            $public_id = substr(random_token(12), 0, 12);
        }
    }
    $db->prepare('UPDATE decks SET public_id = ? WHERE user_id = ? AND slug = ?')->execute([$public_id, $u['id'], $slug]);
    reply(['public_id' => $public_id]);
}

/// A public deck, for anyone with its link: always its latest version.
function public_deck(): void
{
    $id = (string)($_GET['id'] ?? '');
    $q = db()->prepare('SELECT d.data, d.saved_at, u.name FROM decks d JOIN users u ON u.id = d.user_id WHERE d.public_id = ?');
    $q->execute([$id]);
    $d = $q->fetch();
    if (!$d) {
        fail('That public deck doesn\'t exist any more (its owner may have made it private).', 404);
    }
    reply(['deck' => json_decode($d['data']), 'saved_at' => (int)$d['saved_at'], 'owner' => $d['name']]);
}

// ---------------------------------------------------------------- feedback

/// The site's owner: the account with `admin_email`. Email accounts can't
/// be made for an address that already has one, and Discord/Google only
/// join an account by a verified email, so this can't be borrowed.
function is_admin(array $u): bool
{
    $admin = strtolower(cfg('admin_email'));
    return $admin !== '' && strtolower((string)$u['email']) === $admin;
}

function require_admin(): array
{
    $u = require_user();
    if (!is_admin($u)) {
        fail('Only the site\'s owner can see this.', 403);
    }
    return $u;
}

/// A suggestion or issue: saved, then emailed to the owner.
function feedback_send(): void
{
    $in = input();
    $kind = str_in($in, 'kind') === 'issue' ? 'issue' : 'suggestion';
    $message = str_in($in, 'message');
    $contact = strtolower(str_in($in, 'contact'));
    $context = mb_substr(str_in($in, 'context'), 0, 500);
    limit('feedback', client_ip(), 10, 60);
    if (mb_strlen($message) < 3) {
        fail('Write a little more first.');
    }
    if (mb_strlen($message) > 5000) {
        fail('That\'s over 5,000 characters; please shorten it.');
    }
    if ($contact !== '' && !valid_email($contact)) {
        fail('That email address doesn\'t look right (or leave it empty).');
    }
    $u = current_user();
    if ($contact === '' && $u && $u['email']) {
        $contact = (string)$u['email'];
    }
    $db = db();
    $db->prepare('INSERT INTO feedback (kind, message, contact, user_id, user_name, context, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)')
        ->execute([$kind, $message, $contact !== '' ? $contact : null, $u ? $u['id'] : null, $u ? $u['name'] : null, $context, now()]);
    $id = (int)$db->lastInsertId();
    $admin = cfg('admin_email');
    if ($admin !== '') {
        $who = ($u ? $u['name'] . ' (signed in)' : 'someone not signed in') . ($contact !== '' ? ", reply to $contact" : ', no reply address');
        $title = ($kind === 'issue' ? 'Issue' : 'Suggestion') . ' #' . $id;
        $first = mb_substr(preg_replace('/\s+/', ' ', $message), 0, 60);
        $body = "$title from $who\r\n" . ($context !== '' ? "While: $context\r\n" : '') . "\r\n$message\r\n\r\n"
            . "All feedback: " . cfg('site') . "#feedback (sign in as $admin)\r\n";
        if (send_mail($admin, "EDH Builder $title: $first", $body, $contact)) {
            $db->prepare('UPDATE feedback SET emailed = 1 WHERE id = ?')->execute([$id]);
        }
    }
    reply(['ok' => true, 'id' => $id]);
}

function feedback_list(): void
{
    require_admin();
    $rows = db()->query('SELECT * FROM feedback ORDER BY done, id DESC LIMIT 500')->fetchAll();
    $items = array_map(fn($f) => [
        'id' => (int)$f['id'],
        'kind' => $f['kind'],
        'message' => $f['message'],
        'contact' => $f['contact'],
        'user_name' => $f['user_name'],
        'context' => $f['context'],
        'created_at' => $f['created_at'] . ' UTC',
        'done' => (bool)$f['done'],
        'emailed' => (bool)$f['emailed'],
    ], $rows);
    reply(['items' => $items]);
}

/// Marks one done or not done, or deletes it.
function feedback_set(): void
{
    require_admin();
    $in = input();
    $id = isset($in['id']) && is_int($in['id']) ? $in['id'] : 0;
    if (!empty($in['delete'])) {
        db()->prepare('DELETE FROM feedback WHERE id = ?')->execute([$id]);
    } else {
        db()->prepare('UPDATE feedback SET done = ? WHERE id = ?')->execute([empty($in['done']) ? 0 : 1, $id]);
    }
    reply(['ok' => true]);
}

/// How many are waiting, for the owner's menu.
function feedback_count(): int
{
    return (int)db()->query('SELECT COUNT(*) FROM feedback WHERE done = 0')->fetchColumn();
}

/// The site's totals, for the counters in the menu bar: registered users
/// and decks saved in accounts. Anyone may ask.
/// The Challenge rating's Commander Spellbook check, passed on for the web
/// app: Commander Spellbook doesn't let other sites call it from a browser.
/// Only a deck's shape is accepted ({"commanders": [{"card": name}],
/// "main": [...]}, up to 2 commanders and 250 cards), so this can't be used
/// to reach anything else.
function bracket(): never
{
    $in = input();
    $clean = function ($list, int $max): array {
        if (!is_array($list) || count($list) > $max) {
            fail('Bad deck.');
        }
        $out = [];
        foreach ($list as $e) {
            $name = is_array($e) && isset($e['card']) && is_string($e['card']) ? trim($e['card']) : '';
            if ($name === '' || strlen($name) > 200) {
                fail('Bad deck.');
            }
            $out[] = ['card' => $name];
        }
        return $out;
    };
    $body = json_encode(
        ['commanders' => $clean($in['commanders'] ?? null, 2), 'main' => $clean($in['main'] ?? null, 250)],
        JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE
    );
    $ch = curl_init('https://backend.commanderspellbook.com/estimate-bracket');
    curl_setopt_array($ch, [
        CURLOPT_POST => true,
        CURLOPT_POSTFIELDS => $body,
        CURLOPT_RETURNTRANSFER => true,
        CURLOPT_TIMEOUT => 20,
        CURLOPT_HTTPHEADER => ['Accept: application/json', 'Content-Type: application/json', 'User-Agent: edh-builder (mtgjim.com/edh)'],
    ]);
    $reply = curl_exec($ch);
    $status = (int)curl_getinfo($ch, CURLINFO_RESPONSE_CODE);
    curl_close($ch);
    $data = is_string($reply) ? json_decode($reply, true) : null;
    if ($status !== 200 || !is_array($data)) {
        fail("Commander Spellbook didn't answer (HTTP $status).", 502);
    }
    reply($data);
}

/// A deck from Archidekt, Moxfield or EDHREC, for the Import window: those
/// sites don't let a page on another site read them, so the app asks here.
/// Only ever these three addresses, built from a checked id: not a general
/// fetcher. Replies {body: the page's text}.
function deck_page(): never
{
    $site = (string)($_GET['site'] ?? '');
    $id = (string)($_GET['id'] ?? '');
    $urls = [
        'archidekt' => ['/^[0-9]{1,12}$/', 'https://archidekt.com/api/decks/%s/'],
        'moxfield' => ['/^[A-Za-z0-9_-]{1,40}$/', 'https://api2.moxfield.com/v3/decks/all/%s'],
        'edhrec' => ['/^[A-Za-z0-9_-]{1,40}$/', 'https://edhrec.com/deckpreview/%s'],
    ];
    if (!isset($urls[$site]) || !preg_match($urls[$site][0], $id)) {
        fail('Bad deck address.');
    }
    $ch = curl_init(sprintf($urls[$site][1], $id));
    curl_setopt_array($ch, [
        CURLOPT_RETURNTRANSFER => true,
        CURLOPT_FOLLOWLOCATION => false,
        CURLOPT_TIMEOUT => 20,
        CURLOPT_MAXFILESIZE => 5000000,
        CURLOPT_ENCODING => '',
        CURLOPT_HTTPHEADER => [
            'Accept: application/json, text/html;q=0.9',
            'User-Agent: Mozilla/5.0 (compatible; edh-builder; +https://mtgjim.com/edh/)',
        ],
    ]);
    $body = curl_exec($ch);
    $status = (int)curl_getinfo($ch, CURLINFO_RESPONSE_CODE);
    curl_close($ch);
    if ($status === 404) {
        fail("That deck wasn't found. Is it private?", 404);
    }
    if ($status !== 200 || !is_string($body) || strlen($body) > 5000000) {
        fail("the site refused (HTTP $status)", 502);
    }
    reply(['body' => $body]);
}

function stats(): never
{
    $users = (int)db()->query('SELECT COUNT(*) FROM users')->fetchColumn();
    $decks = (int)db()->query('SELECT COUNT(*) FROM decks')->fetchColumn();
    reply(['users' => $users, 'decks' => $decks]);
}

// ---------------------------------------------------------------- routing

$action = (string)($_GET['a'] ?? '');
$changes = ['signup', 'login', 'logout', 'forgot', 'reset', 'deck_put', 'deck_delete', 'deck_public', 'feedback', 'feedback_set', 'avatar_put', 'bracket'];
if (in_array($action, $changes, true)) {
    if ($_SERVER['REQUEST_METHOD'] !== 'POST' || ($_SERVER['HTTP_X_EDH'] ?? '') !== '1') {
        fail('Bad request.', 400);
    }
}

try {
    switch ($action) {
        case 'me':
            $u = current_user();
            $me = ['user' => $u ? user_reply($u) : null, 'providers' => providers()];
            if ($u && is_admin($u)) {
                $me['feedback_waiting'] = feedback_count();
            }
            reply($me);
        case 'signup':
            signup();
        case 'login':
            login();
        case 'logout':
            logout();
        case 'forgot':
            forgot();
        case 'reset':
            reset_password();
        case 'oauth_start':
            oauth_start();
        case 'oauth_done':
            oauth_done();
        case 'decks':
            deck_list();
        case 'deck':
            deck_get();
        case 'deck_put':
            deck_put();
        case 'deck_delete':
            deck_delete();
        case 'deck_public':
            deck_public();
        case 'public':
            public_deck();
        case 'feedback':
            feedback_send();
        case 'feedback_list':
            feedback_list();
        case 'feedback_set':
            feedback_set();
        case 'stats':
            stats();
        case 'bracket':
            bracket();
        case 'deck_page':
            deck_page();
        case 'avatar_put':
            avatar_put();
        default:
            fail('Unknown action.', 404);
    }
} catch (Throwable $e) {
    error_log('edh api: ' . $e->getMessage());
    fail('The server had a problem. Try again in a moment.', 500);
}
