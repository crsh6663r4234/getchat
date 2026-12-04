// Muhabbet 6.0.0 ships as GhostChat's next signed update: installs must
// upgrade in place (same identifier, updater key and feed, pinned MSI upgrade
// code) while the databases start fresh (muhabbet.sqlite).
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');

const root = path.join(__dirname, '..');
const read = file => fs.readFileSync(path.join(root, file), 'utf8');
const config = JSON.parse(read('crates/desktop/tauri.conf.json'));

const tests = [];
const test = (name, fn) => tests.push({ name, fn });

test('tauri config is Muhabbet 6.0.0 but keeps the update identity', () => {
  assert.equal(config.productName, 'Muhabbet');
  assert.equal(config.app.windows[0].title, 'Muhabbet');
  assert.equal(config.version, '6.0.0');
  assert.equal(config.identifier, 'app.ghostchat.desktop');
  assert.equal(config.bundle.windows.wix.upgradeCode, '37704b92-4bfb-5fa1-a8a3-70a790df294e');
  assert.equal(config.plugins.updater.pubkey, 'dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEYxMjY3RDk0QkQyMjNFMDAKUldRQVBpSzlsSDBtOGI5V3VCOFNTd1J6c1NuSU9PRUJVaFM4bVFXWC9IK29GQktXQmFUR05RQTEK');
  assert.deepEqual(config.plugins.updater.endpoints, ['https://github.com/crsh6663r4234/getchat/releases/latest/download/latest.json']);
});

test('the referenced icon exists', () => {
  for (const icon of config.bundle.icon) assert.ok(fs.existsSync(path.join(root, 'crates/desktop', icon)), icon);
});

test('both servers default to muhabbet.sqlite and never to ghostchat.sqlite', () => {
  for (const file of ['crates/server/src/main.rs', 'crates/desktop/src/main.rs']) {
    const text = read(file);
    assert.ok(text.includes('"muhabbet.sqlite"'), `${file} defaults to muhabbet.sqlite`);
    assert.ok(!text.includes('"ghostchat.sqlite"'), `${file} has no ghostchat.sqlite default`);
  }
});

test('the stable release notes explain the fresh start in Turkish', () => {
  const text = read('.github/workflows/release.yml');
  assert.match(text, /GhostChat artık Muhabbet/);
  assert.match(text, /yeniden kayıt/);
  assert.match(text, /ghostchat\.sqlite/);
  assert.match(text, /GHOSTCHAT_DATABASE/);
  assert.match(text, /Before updating/);
});

test('the .ico has the ICO header and a 256 px image', () => {
  const ico = fs.readFileSync(path.join(root, 'crates/desktop/icons/ghostchat.ico'));
  assert.deepEqual([...ico.subarray(0, 4)], [0, 0, 1, 0], 'ICO header 00 00 01 00');
  const count = ico.readUInt16LE(4);
  assert.ok(count >= 1, 'at least one image');
  const sizes = [];
  for (let i = 0; i < count; i++) {
    const entry = 6 + 16 * i;
    // A width/height byte of 0 means 256.
    sizes.push([ico[entry] || 256, ico[entry + 1] || 256]);
  }
  assert.ok(sizes.some(([w, h]) => w === 256 && h === 256), `a 256x256 image (found ${JSON.stringify(sizes)})`);
});

test('the stable release notes say the old database is moved aside', () => {
  const text = read('.github/workflows/release.yml');
  assert.match(text, /muhabbet\.sqlite/);
  assert.ok(!/aynı dosyayı kullanmaya devam/.test(text), 'no claim that GHOSTCHAT_DATABASE keeps the old file');
});

test('desktop commands include scoped call capture consent', () => {
  const text = read('crates/desktop/src/main.rs');
  const match = text.match(/generate_handler!\[([\s\S]*?)\]/);
  assert.ok(match, 'generate_handler! list found');
  const commands = match[1].split(',').map(name => name.trim()).filter(Boolean).sort();
  const expected = [
    'api_base', 'credential_get', 'credential_set', 'credential_delete',
    'credential_get_recovery', 'credential_set_recovery', 'credential_delete_recovery',
    'get_start_at_login', 'set_start_at_login', 'check_for_update', 'install_update',
    'show_desktop_notification', 'authorize_capture',
  ].sort();
  assert.deepEqual(commands, expected);
  assert.equal(config.plugins['deep-link'], undefined);
  assert.equal(config.bundle.shortDescription, 'Arkadaşlarınla sohbet');
  assert.equal(config.bundle.longDescription, 'Arkadaşlarınla mesajlaş, grup kur, dosya paylaş; sunucunu kendin de kurabilirsin.');
  const cargo = read('crates/desktop/Cargo.toml');
  assert.ok(!cargo.includes('deep-link'), 'no deep-link dependency or feature');
  for (const gone of ['crypto', 'crypto_attachments', 'crypto_planner', 'identity_recovery', 'secure_vault']) {
    assert.ok(!fs.existsSync(path.join(root, `crates/desktop/src/${gone}.rs`)), `${gone}.rs is deleted`);
  }
});

test('the beta release titles and notes say Muhabbet, with the stable Muhabbet paragraph', () => {
  const beta = read('.github/workflows/release-beta.yml');
  const stable = read('.github/workflows/release.yml');
  const paragraph = stable.split(/\r?\n/).find(line => line.includes('**GhostChat artık Muhabbet.**'));
  assert.ok(paragraph, 'release.yml has the Muhabbet paragraph');
  assert.ok(beta.split(/\r?\n/).some(line => line.trim() === paragraph.trim()), 'the beta notes carry the same paragraph');
  assert.match(beta, /notes = "Muhabbet \$\(\$config\.version\) beta \(\$releaseTag\)"/);
  assert.match(beta, /## Muhabbet \$\(\$config\.version\) beta \(\$releaseTag\)/);
  assert.match(beta, /--title "Muhabbet \$releaseTag"/);
  assert.match(beta, /--title "Muhabbet beta feed"/);
  assert.ok(!/--title "GhostChat/.test(beta), 'no release title says GhostChat');
});

test('the start-at-login repair runs only in release builds', () => {
  const text = read('crates/desktop/src/main.rs');
  const calls = [...text.matchAll(/^(.*)\brepair_run_entries\(\)(?!\s*->)/gm)];
  assert.ok(calls.length >= 1, 'repair_run_entries() is called');
  for (const call of calls) {
    const before = text.slice(0, call.index).trimEnd().split('\n');
    const attribute = before[before.length - 1].trim();
    assert.match(attribute, /^#\[cfg\(.*not\(debug_assertions\).*\)\]$/, `the call is gated by cfg(not(debug_assertions)), found: ${attribute}`);
  }
  const definition = text.match(/((?:#\[[^\n]*\]\s*\n)*)fn repair_run_entries\(\)/);
  assert.ok(definition, 'repair_run_entries is defined');
  assert.match(definition[1], /not\(debug_assertions\)/, 'the function itself is release-only');
});

let failed = 0;
for (const { name, fn } of tests) {
  try { fn(); console.log(`ok - ${name}`); } catch (error) { failed++; console.error(`not ok - ${name}\n  ${error.message}`); }
}
if (failed) process.exit(1);
