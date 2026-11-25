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

let failed = 0;
for (const { name, fn } of tests) {
  try { fn(); console.log(`ok - ${name}`); } catch (error) { failed++; console.error(`not ok - ${name}\n  ${error.message}`); }
}
if (failed) process.exit(1);
