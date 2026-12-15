const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const path=require('node:path');
function rig() {
  const events=[],watches=new Map();
  const request={requestId:'r1',path:'C:/a.py',lines:'1',scrollMs:0};
  const noop=()=>({dispose(){}});
  const vscode={Range:class{constructor(a,b,c,d){this.start={line:a};this.end={line:c};}},ThemeColor:class{},
    Uri:{file:p=>p},TextEditorRevealType:{Default:0,AtTop:1},ConfigurationTarget:{Global:1},
    workspace:{workspaceFolders:[],openTextDocument:async()=>({lineCount:2,lineAt:()=>({text:'x'})}),onDidChangeWorkspaceFolders:noop,
      getConfiguration:()=>({get:()=>false})},
    window:{activeTextEditor:null,visibleTextEditors:[],createTextEditorDecorationType:noop,
      onDidChangeActiveTextEditor:noop,onDidChangeTextEditorSelection:noop,
      showTextDocument:async()=>({setDecorations(){},revealRange(){},visibleRanges:[{start:{line:0},end:{line:10}}]})}};
  let watching=false;
  const fakeFs={mkdirSync(){},existsSync:()=>watching,writeFileSync:(p,s)=>{if(p.includes('command-event-'))events.push(JSON.parse(s));},
    readFileSync:()=>JSON.stringify(request),watchFile:(p,o,cb)=>watches.set(path.basename(p),cb)};
  const context={require:id=>id==='vscode'?vscode:id==='fs'?fakeFs:require(id.startsWith('.')?path.join(__dirname,id):id),
    module:{exports:{}},process:{pid:1,env:{}},console,setTimeout,clearTimeout,setInterval:()=>1,clearInterval(){}};
  vm.runInNewContext(fs.readFileSync(path.join(__dirname,'extension.js'),'utf8'),context);
  context.module.exports.activate({subscriptions:[]});
  watching=true;
  return {events,watches,vscode};
}
test('Cursor emits ready only after the document is shown',async()=>{
  const {events,watches,vscode}=rig(); let release;
  vscode.window.showTextDocument=()=>new Promise(resolve=>{release=resolve;});
  const run=watches.get('cursor-goto.json')(); await new Promise(setImmediate);
  assert.deepEqual(events.map(e=>e.status),['opening']);
  release({setDecorations(){},revealRange(){},visibleRanges:[]}); await run;
  assert.equal(events.at(-1).status,'ready'); assert.equal(events.at(-1).source,'cursor');
});
test('Cursor reports a load error with its request id',async()=>{
  const {events,watches,vscode}=rig();
  vscode.workspace.openTextDocument=async()=>{throw Error('missing file');};
  await watches.get('cursor-goto.json')();
  assert.equal(events.at(-1).status,'error'); assert.equal(events.at(-1).id,'r1');
});
