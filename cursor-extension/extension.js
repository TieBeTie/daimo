// Reports the active editor tab to a local state file. Nothing leaves the machine from here.
const vscode = require("vscode");
const fs = require("fs");
const os = require("os");
const path = require("path");
const {lineRanges,tokenRanges}=require('./highlight');
const {context: windowContext} = require('./context');

// the one place Daimo keeps its own data, the same choice as core state.rs: ~/.tutor-mcp of the first installs, else
// %LOCALAPPDATA%\Daimo, or the folder Tutor an installation up to 0.1.45 left there
const OLD_STATE_DIR = path.join(os.homedir(), ".tutor-mcp");
const stateIn = (local) => { const [now, before] = [path.join(local, "Daimo"), path.join(local, "Tutor")]; return !fs.existsSync(now) && fs.existsSync(before) ? before : now; };
const STATE_DIR = fs.existsSync(OLD_STATE_DIR) || !process.env.LOCALAPPDATA ? OLD_STATE_DIR : stateIn(process.env.LOCALAPPDATA);
const STATE_FILE = path.join(STATE_DIR, "active.json");
const WINDOW_FILE = path.join(STATE_DIR, `window-cursor-${process.pid}.json`);
// Daimo names here the version it copied into the extension's folder (core plugin_update.rs); another version than
// this one restarts the extension host, which loads the new files
const RELOAD_FILE = path.join(STATE_DIR, 'cursor-reload.json');
const {due} = require('./reload');
const VERSION = require('./package.json').version;

let timer;

// each step of a command in its own log beside the state (cursor-extension.log): when the command came, what it sent
function trace(text) {
  try { fs.mkdirSync(STATE_DIR,{recursive:true}); fs.appendFileSync(path.join(STATE_DIR,'cursor-extension.log'),`${new Date().toISOString()} ${text}
`); } catch(_) {}
}

function commandEvent(request,status,reason) {
  trace(`${request?.requestId||'-'} ${status}${reason?' '+reason:''} ${request?.path||''}`);
  if(!/^[a-zA-Z0-9-]+$/.test(request?.requestId||''))return;
  const event={id:request.requestId,source:'cursor',status,target:request.path};
  if(reason)event.reason=reason;
  fs.mkdirSync(STATE_DIR,{recursive:true});
  fs.writeFileSync(path.join(STATE_DIR,`command-event-${event.id}.json`),JSON.stringify(event));
}

function reportWindow() {
  const editor = vscode.window.activeTextEditor;
  fs.mkdirSync(STATE_DIR, { recursive: true });
  fs.writeFileSync(WINDOW_FILE, JSON.stringify(windowContext((vscode.workspace.workspaceFolders || []).map(f => f.uri.fsPath), editor?.document.uri.scheme === 'file' ? editor.document.uri.fsPath : null, VERSION)));
}
function report() {
  reportWindow();
  const editor = vscode.window.activeTextEditor;
  if (!editor || editor.document.uri.scheme !== "file") return;
  const sel = editor.selection;
  const state = {
    path: editor.document.uri.fsPath,
    line: sel.active.line + 1,
    selection: sel.isEmpty ? null : [sel.start.line + 1, sel.end.line + 1],
    updated: new Date().toISOString(),
  };
  fs.mkdirSync(STATE_DIR, { recursive: true });
  fs.writeFileSync(STATE_FILE, JSON.stringify(state));
}

function schedule() {
  clearTimeout(timer);
  timer = setTimeout(report, 300);
}

function activate(context) {
  trace(`activated, pid ${process.pid}`);
  const heartbeat = setInterval(reportWindow, 10000);
  context.subscriptions.push({dispose(){clearInterval(heartbeat); try { fs.unlinkSync(WINDOW_FILE); } catch (_) {} }});
  const commandFile=path.join(STATE_DIR,'cursor-goto.json');
  const releaseFile=path.join(STATE_DIR,'cursor-release');
  const decoration=vscode.window.createTextEditorDecorationType({isWholeLine:true,backgroundColor:new vscode.ThemeColor('editor.wordHighlightStrongBackground'),borderWidth:'0 0 0 3px',borderStyle:'solid',borderColor:'#e6a452'});
  const tokenDecoration=vscode.window.createTextEditorDecorationType({backgroundColor:new vscode.ThemeColor('editor.wordHighlightStrongBackground'),border:'1px solid #e6a452',borderRadius:'2px'});
  let generation=0,expiry,glideTimer;
  let pending=Promise.resolve();
  const show=()=>{
    let request;
    pending=pending.then(async()=>{
      if(!fs.existsSync(commandFile))return;
      request=JSON.parse(fs.readFileSync(commandFile,'utf8'));
      trace(`${request.requestId||'-'} command ${request.kind||'goto'} ${request.path||''}`);
      if(request.deadline && Date.now()>request.deadline){trace(`${request.requestId||'-'} past its deadline, dropped`);return;}
      if(request.kind==='project') {
        const same=p=>p.replace(/\\/g,'/').toLowerCase();
        if((vscode.workspace.workspaceFolders||[]).some(f=>same(f.uri.fsPath)===same(request.path)))commandEvent(request,'ready');
        return;
      }
      // the command is taken: Daimo holds its speech until ready, the plugin is known to be here
      commandEvent(request,'opening');
      const document=await vscode.workspace.openTextDocument(vscode.Uri.file(request.path));
      const editor=await vscode.window.showTextDocument(document,{preview:false,preserveFocus:false});
      const spans=lineRanges(request.lines,document.lineCount);
      const ranges=spans.map(([a,b])=>new vscode.Range(a-1,0,b-1,document.lineAt(b-1).text.length));
      if(!ranges.length)throw Error('no valid lines');
      clearTimeout(expiry);generation++;
      vscode.window.visibleTextEditors.forEach(e=>{e.setDecorations(decoration,[]);e.setDecorations(tokenDecoration,[]);});
      if(request.pieces?.length) {
        const tokens=[];
        for(const [a,b] of spans) for(let line=a-1;line<b;line++) {
          for(const [from,to] of tokenRanges(document.lineAt(line).text,request.pieces)) tokens.push(new vscode.Range(line,from,line,to));
        }
        editor.setDecorations(tokenDecoration,tokens);
      } else editor.setDecorations(decoration,ranges);
      // the same glide as in Obsidian: the same time (scroll_ms) and the same slowing down at the end, so the editor's
      // own smooth scrolling is off and the shift is made here, line by line
      const editorConfig=vscode.workspace.getConfiguration('editor');
      if(editorConfig.get('smoothScrolling')!==false)await editorConfig.update('smoothScrolling',false,vscode.ConfigurationTarget.Global);
      clearInterval(glideTimer);
      const view=editor.visibleRanges[0], first=ranges[0].start.line, last=ranges[0].end.line;
      const margin=2, visible=view&&first>=view.start.line+margin&&last<=view.end.line-margin;
      if(visible){commandEvent(request,'ready');return;}
      const ms=Number(request.scrollMs)||0;
      if(!view||ms<=0){editor.revealRange(ranges[0],vscode.TextEditorRevealType.Default);commandEvent(request,'ready');return;}
      // the top line goes from where it is to where the place is brought into view with a margin; never a centring
      const from=view.start.line, height=view.end.line-view.start.line;
      const to=first<view.start.line+margin?Math.max(first-margin,0):Math.max(last+margin-height,0);
      const t0=Date.now();
      await new Promise(resolve=>{glideTimer=setInterval(()=>{
        const k=Math.min((Date.now()-t0)/ms,1), line=Math.round(from+(to-from)*(1-Math.pow(1-k,3)));
        editor.revealRange(new vscode.Range(line,0,line,0),vscode.TextEditorRevealType.AtTop);
        if(k>=1){clearInterval(glideTimer);resolve();}
      },16);});
      commandEvent(request,'ready');
    }).catch(e=>{console.error('Tutor code highlight:',e);commandEvent(request,'error',String(e.message||e));});
    return pending;
  };
  const release=()=>{
    const id=generation;clearTimeout(expiry);
    expiry=setTimeout(()=>{if(id===generation)vscode.window.visibleTextEditors.forEach(e=>{e.setDecorations(decoration,[]);e.setDecorations(tokenDecoration,[]);});},1200);
  };
  const reloadIfAsked=async()=>{
    let asked='';
    try { asked=fs.readFileSync(RELOAD_FILE,'utf8'); } catch(_) { return; }
    if(!due(asked,VERSION))return;
    trace(`Daimo asks for version ${asked.trim()}, running ${VERSION}: restarting the extension host`);
    await vscode.commands.executeCommand('workbench.action.restartExtensionHost');
  };
  fs.watchFile(RELOAD_FILE,{interval:300},reloadIfAsked);
  fs.watchFile(commandFile,{interval:100},show);
  fs.watchFile(releaseFile,{interval:100},release);
  context.subscriptions.push(decoration,tokenDecoration,{dispose(){clearTimeout(timer);clearTimeout(expiry);fs.unwatchFile(commandFile,show);fs.unwatchFile(releaseFile,release);fs.unwatchFile(RELOAD_FILE,reloadIfAsked);}});
  context.subscriptions.push(
    vscode.window.onDidChangeActiveTextEditor(schedule),
    vscode.window.onDidChangeTextEditorSelection(schedule),
    vscode.workspace.onDidChangeWorkspaceFolders(schedule),
  );
  report();
  if(fs.existsSync(commandFile))show();
}

module.exports = { activate, deactivate() {} };
