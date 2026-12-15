// Daimo updates the plugin's files and names the version in obsidian-reload.json (core plugin_update.rs): the plugin
// loads itself again when that version is not its own, and its window report names the version it runs.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const {due} = require('./reload');

function rig(asked) {
  const written = [];
  const fakeFs = {existsSync:()=>true, mkdirSync(){}, appendFileSync(){}, readFileSync:()=>asked,
    writeFileSync(p,s){written.push([path.basename(p),JSON.parse(s)]);}};
  const requireMock = id => id === 'obsidian' ? {Plugin:class{}, MarkdownView:class{}, Notice:class{}} : id === 'fs' ? fakeFs
    : require(id.startsWith('.') ? path.join(__dirname,id) : id);
  const context = {require:requireMock,module:{exports:{}},process:{pid:7,env:{}},setTimeout,clearTimeout};
  vm.runInNewContext(fs.readFileSync(path.join(__dirname,'main.js'),'utf8'),context);
  const p = new context.module.exports();
  p.manifest = {id:'tutor-active-tab', version:'0.0.15'};
  p.windowFile = 'window-obsidian-7.json';
  p.app = {vault:{configDir:'.obsidian',adapter:{getBasePath:()=>'C:/Vault',getFullPath:x=>path.join(__dirname,path.basename(x))}},workspace:{getActiveFile:()=>null}};
  let reloads = 0;
  p.reload = async () => { reloads++; };
  p.log = () => {};
  return {p,written,reloads:()=>reloads};
}

test('a version other than its own is due, its own or a broken file is not', () => {
  assert.equal(due('{"version":"0.0.16"}','0.0.15'), true);
  assert.equal(due('{"version":"0.0.15"}','0.0.15'), false, 'no reload after the reload itself');
  assert.equal(due('half writ','0.0.15'), false);
  assert.equal(due('{}','0.0.15'), false);
});

test('the plugin reloads when Daimo names a new version', () => {
  const r = rig('{"version":"0.0.16"}');
  r.p.reloadIfAsked();
  assert.equal(r.reloads(), 1);
});

test('the plugin stays when Daimo names the version it runs', () => {
  const r = rig('{"version":"0.0.15"}');
  r.p.reloadIfAsked();
  assert.equal(r.reloads(), 0);
});

test('the window report names the version the plugin runs', () => {
  const r = rig('');
  r.p.reportWindow();
  const [name, report] = r.written.at(-1);
  assert.equal(name, 'window-obsidian-7.json');
  assert.equal(report.version, '0.0.15');
});

test('the plugin watches the file Daimo names the version in', () => {
  const source = fs.readFileSync(path.join(__dirname,'main.js'),'utf8');
  assert.match(source, /"obsidian-reload\.json"/);
  assert.match(source, /watchFile\(RELOAD_FILE/);
});
