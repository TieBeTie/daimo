// Daimo updates the extension's files in place and names the version in cursor-reload.json (core plugin_update.rs):
// the extension restarts the extension host when that version is not its own, and its window report names its version.
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const path=require('node:path');
const {due}=require('./reload');
const mine=require('./package.json').version;

function rig(asked) {
  const watches=new Map(),commands=[],windows=[];
  const noop=()=>({dispose(){}});
  const vscode={Range:class{},ThemeColor:class{},Uri:{file:p=>p},TextEditorRevealType:{},ConfigurationTarget:{Global:1},
    commands:{executeCommand:async id=>{commands.push(id);}},
    workspace:{workspaceFolders:[{uri:{fsPath:'C:/work'}}],onDidChangeWorkspaceFolders:noop,getConfiguration:()=>({get:()=>false})},
    window:{activeTextEditor:null,visibleTextEditors:[],createTextEditorDecorationType:noop,
      onDidChangeActiveTextEditor:noop,onDidChangeTextEditorSelection:noop}};
  const fakeFs={mkdirSync(){},existsSync:()=>false,appendFileSync(){},unlinkSync(){},
    writeFileSync:(p,s)=>{if(path.basename(p).startsWith('window-cursor-'))windows.push(JSON.parse(s));},
    readFileSync:()=>asked,watchFile:(p,o,cb)=>watches.set(path.basename(p),cb),unwatchFile(){}};
  const context={require:id=>id==='vscode'?vscode:id==='fs'?fakeFs:require(id.startsWith('.')?path.join(__dirname,id):id),
    module:{exports:{}},process:{pid:1,env:{}},console,setTimeout,clearTimeout,setInterval:()=>1,clearInterval(){}};
  vm.runInNewContext(fs.readFileSync(path.join(__dirname,'extension.js'),'utf8'),context);
  context.module.exports.activate({subscriptions:[]});
  return {watches,commands,windows};
}

test('a version other than its own is due, its own or a broken file is not',()=>{
  assert.equal(due('{"version":"9.9.9"}','0.0.2'),true);
  assert.equal(due('{"version":"0.0.2"}','0.0.2'),false);
  assert.equal(due('{"vers','0.0.2'),false);
});

test('a new version named restarts the extension host, which loads the new files',async()=>{
  const r=rig('{"version":"9.9.9"}');
  await r.watches.get('cursor-reload.json')();
  assert.deepEqual(r.commands,['workbench.action.restartExtensionHost']);
});

test('its own version named restarts nothing',async()=>{
  const r=rig(JSON.stringify({version:mine}));
  await r.watches.get('cursor-reload.json')();
  assert.deepEqual(r.commands,[]);
});

test('the window report names the version the extension runs',()=>{
  const r=rig('');
  r.watches.get('cursor-reload.json');
  assert.ok(r.windows.length>0,'activate reports the window');
  assert.equal(r.windows.at(-1).version,mine);
});
