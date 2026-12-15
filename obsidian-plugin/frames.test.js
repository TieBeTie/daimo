const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');

test('voice-start signal removes held and silent frames immediately', () => {
  const watches = new Map();
  class Plugin {
    register() {} registerEvent() {} registerDomEvent() {} registerObsidianProtocolHandler() {}
  }
  const fakeFs = {existsSync:()=>false, watchFile: (p, opts, callback) => watches.set(path.basename(p), callback),
    unwatchFile() {}, mkdirSync() {}, appendFileSync() {}};
  const load = (id) => id === 'obsidian' ? {Plugin} : id === 'fs' ? fakeFs :
    id.endsWith('pointer.js') ? {installPointer() {}} : id.endsWith('canvas-fit.js') ? {installCanvasFit(){}} :
    id.endsWith('canvas-goto.js') ? {} : id.endsWith("pdf-selection.js") ? {pdfSelection() { return null; }, pdfOpen() { return false; }} : require(id);
  const context = {require: load, module: {exports: {}}, document: {}, process:{pid:1,env:{}}, setTimeout, clearTimeout,setInterval:()=>1,clearInterval(){}};
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, 'main.js'), 'utf8'), context);
  const plugin = new context.module.exports();
  plugin.app = {vault: {getName:()=> 'vault',configDir: '.obsidian', adapter: {getFullPath: p => p}},
    workspace: {on() {}, onLayoutReady() {}}};
  plugin.manifest = {id: 'tutor-active-tab', version: 'test'};
  plugin.onload();
  const removed = [];
  plugin.frames = [{undo: immediate => removed.push(immediate)}, {undo: immediate => removed.push(immediate)}];
  const clear = watches.get('clear-frames');
  assert.equal(typeof clear, 'function');
  clear();
  assert.deepEqual(removed, [true, true]);
  assert.equal(plugin.frames.length, 0);
});
