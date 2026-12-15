const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');

function rig() {
  const written = [];
  class MarkdownView { getViewData() { return 'a\nb'; } }
  const fakeFs = {existsSync:()=>true, mkdirSync(){}, appendFileSync(){}, writeFileSync(p,s){written.push([p,JSON.parse(s)]);}};
  const requireMock = id => id === 'obsidian' ? {Plugin:class{}, MarkdownView, Notice:class{}} : id === 'fs' ? fakeFs : require(id);
  const context = {require:requireMock,module:{exports:{}},setTimeout,clearTimeout,
    requestAnimationFrame: cb => setImmediate(cb)};
  vm.runInNewContext(fs.readFileSync(path.join(__dirname,'main.js'),'utf8'),context);
  const p = new context.module.exports();
  const view = new MarkdownView();
  const file = {path:'a.md',extension:'md'};
  const leaf = {view,openFile:async()=>{}};
  p.app={vault:{getName:()=> 'vault',adapter:{getFullPath:()=> 'C:/a.md',getBasePath:()=> 'C:/'},getFiles:()=>[file]},
    workspace:{iterateAllLeaves(){},iterateRootLeaves(){},getMostRecentLeaf:()=>null,getLeaf:()=>leaf,setActiveLeaf(){},onLayoutReady:cb=>cb()}};
  p.frames=[];
  return {p,leaf,written};
}
test('note readiness arrives only after openFile completes',async()=>{
  const {p,leaf,written}=rig();
  let release;
  leaf.openFile=()=>new Promise(resolve=>{release=resolve;});
  const showing=p.goto({path:'C:/a.md',requestId:'r1'});
  await new Promise(setImmediate);
  assert.deepEqual(written.map(w=>w[1].status),['opening'],'taken, not ready yet');
  release(); await showing;
  assert.equal(written.at(-1)[1].status,'ready');
  assert.equal(written.at(-1)[1].id,'r1');
  assert.equal(written.at(-1)[1].source,'obsidian');
});
test('missing note produces the same event shape with an error reason',async()=>{
  const {p,written}=rig();
  await p.goto({path:'C:/missing.md',requestId:'r2'});
  assert.equal(written.at(-1)[1].status,'error');
  assert.match(written.at(-1)[1].reason,/no such note/);
});
test('a goto that arrives while Obsidian is still starting waits for its layout, then opens',async()=>{
  const {p,written}=rig();
  let ready=false; const waiting=[];
  const getLeaf=p.app.workspace.getLeaf;
  p.app.workspace.getLeaf=(...a)=>{ if(!ready) throw new Error('No tab group found.'); return getLeaf(...a); };
  p.app.workspace.onLayoutReady=cb=>{ if(ready) cb(); else waiting.push(cb); };
  const showing=p.goto({path:'C:/a.md',requestId:'r3'});
  await new Promise(setImmediate);
  assert.deepEqual(written.map(w=>w[1].status),['opening'],'the command is taken at once; no error while the layout is not ready');
  ready=true; waiting.forEach(cb=>cb());
  await showing;
  assert.equal(written.at(-1)[1].status,'ready');
});
test('a goto that starts a closed Obsidian waits for its files and tabs: no "no such note" before the layout is ready',async()=>{
  const {p,written}=rig();
  let ready=false; const waiting=[];
  const getFiles=p.app.vault.getFiles;
  p.app.vault.getFiles=()=>ready?getFiles():[];
  p.app.workspace.onLayoutReady=cb=>{ if(ready) cb(); else waiting.push(cb); };
  const showing=p.goto({path:'C:/a.md',requestId:'r4'});
  await new Promise(setImmediate);
  assert.deepEqual(written.map(w=>w[1].status),['opening']);
  ready=true; waiting.forEach(cb=>cb());
  await showing;
  assert.equal(written.at(-1)[1].status,'ready');
});
test('a note opens as a tab of the main window, even when another window of Obsidian shows it already',async()=>{
  const {p,leaf,written}=rig();
  const asked=[]; let activated=null;
  const main={view:{file:{path:'other.md'}}};
  const popout={view:Object.assign(Object.create(leaf.view),{file:{path:'a.md'}}),openFile:async()=>{}};
  p.app.workspace.iterateAllLeaves=cb=>{cb(main);cb(popout);};
  p.app.workspace.iterateRootLeaves=cb=>cb(main);
  p.app.workspace.getMostRecentLeaf=()=>main;
  p.app.workspace.setActiveLeaf=l=>{activated=activated||l;};
  p.app.workspace.getLeaf=kind=>{asked.push(kind);return leaf;};
  await p.goto({path:'C:/a.md',requestId:'r5'});
  assert.deepEqual(asked,['tab'],'a new tab, never a window of its own');
  assert.equal(activated,main,'in the main window');
  assert.equal(written.at(-1)[1].status,'ready');
});
// The demo (2026-12-05, 19:11): «Attention explained» stood in its tab while Obsidian was minimized, a goto to it
// opened a second tab of the same note. A tab Obsidian has not loaded yet holds a deferred view, not a MarkdownView,
// though its state names the file: it is still the tab of that note and is loaded and reused.
test('a goto to a note whose tab is not loaded yet reuses that tab, no second one',async()=>{
  const {p,leaf,written}=rig();
  const MarkdownView=leaf.view.constructor;
  const tab={view:{getViewType:()=> 'markdown'},getViewState:()=>({type:'markdown',state:{file:'a.md'}}),
    async loadIfDeferred(){ tab.view=new MarkdownView(); }, openFile:async()=>{ throw new Error('reopened'); }};
  p.app.workspace.iterateRootLeaves=cb=>cb(tab);
  let asked=0; p.app.workspace.getLeaf=()=>{asked++;return leaf;};
  await p.goto({path:'C:/a.md',requestId:'r9'});
  assert.equal(asked,0,'no new tab');
  assert.equal(written.at(-1)[1].status,'ready');
});
