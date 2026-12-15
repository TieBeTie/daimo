const {test}=require('node:test');
const assert=require('node:assert/strict');
const {openCommand}=require('./readiness');
function rig(){
 const updated=new Set(),removed=new Set(),events=[];
 const signal=set=>({addListener:f=>set.add(f),removeListener:f=>set.delete(f)});
 const chrome={tabs:{onUpdated:signal(updated),onRemoved:signal(removed),create:async()=>({id:4,status:'loading'}),query:async()=>[],
  get:async()=>({id:4,status:'loading'})}};
 return {chrome,events,update:(id,change,tab)=>updated.forEach(f=>f(id,change,tab)),remove:id=>removed.forEach(f=>f(id))};
}
test('browser readiness means matching tab completed, not tab creation',async()=>{
 const r=rig(); await openCommand(r.chrome,{requestId:'r1',target:'https://example.com',deadline:Date.now()+1000},e=>r.events.push(e));
 assert.equal(r.events.length,1);
 r.update(9,{status:'complete'},{url:'https://elsewhere.com'});assert.equal(r.events.length,1);
 r.update(4,{status:'complete'},{url:'https://example.com'});
 assert.equal(r.events[0].status,'opening','the command is taken at once: the core waits for ready however long the page loads');
 assert.equal(r.events[1].status,'ready');assert.equal(r.events[1].source,'browser');assert.equal(r.events[1].id,'r1');
});
test('closing a loading tab produces an error event',async()=>{
 const r=rig();await openCommand(r.chrome,{requestId:'r2',target:'https://example.com',deadline:Date.now()+1000},e=>r.events.push(e));
 r.remove(4);assert.equal(r.events.at(-1).status,'error');assert.match(r.events.at(-1).reason,/closed/);
});
test('a newly opened navigation tab brings its window forward before the page is ready',async()=>{
 const r=rig();const focused=[];
 r.chrome.tabs.create=async()=>({id:4,windowId:2,status:'loading'});
 r.chrome.windows={update:async(id,change)=>focused.push([id,change])};
 await openCommand(r.chrome,{requestId:'r10',target:'https://example.com',deadline:Date.now()+1000},e=>r.events.push(e));
 assert.deepEqual(focused,[[2,{focused:true}]]);
 assert.deepEqual(r.events.map(e=>e.status),['opening']);
 r.update(4,{status:'complete'},{url:'https://example.com'});
 assert.equal(r.events.at(-1).status,'ready');
});
test('observing browser startup waits for the requested tab to appear',async()=>{
 const r=rig();r.chrome.tabs.query=async()=>[];
 await openCommand(r.chrome,{requestId:'r3',target:'https://example.com',observe:true,deadline:Date.now()+1000},e=>r.events.push(e));
 assert.equal(r.events.filter(e=>e.status!=='opening').length,0);
 r.update(4,{status:'loading'},{url:'https://example.com'});
 r.update(4,{status:'complete'},{url:'https://example.com'});
 assert.equal(r.events.at(-1).status,'ready');
});

test('research reuses its tab without reporting the previous page as loaded', async () => {
 const r = rig();
 const previousUrl = 'https://example.net/old';
 const target = 'https://example.net/new';
 r.chrome.tabs.update = async id => ({id});
 r.chrome.tabs.get = async id => ({id, status:'complete', url:previousUrl});
 await openCommand(r.chrome, {requestId:'web-1', kind:'web_fetch', tabId:4, previousUrl, target,
   deadline:Date.now()+1000}, event=>r.events.push(event));
 assert.equal(r.events.length, 0);
 r.update(4, {status:'complete'}, {url:target});
 assert.equal(r.events[0].loadedUrl, target);
 assert.equal(r.events[0].tabId, 4);
});

test('a page already open in a tab is brought to the front, not opened again in a new tab',async()=>{
 const r=rig();const made=[];const shown=[];
 const open={id:7,windowId:2,status:'complete',url:'https://docs.google.com/spreadsheets/d/abc/edit#gid=1'};
 r.chrome.tabs.query=async()=>[open];
 r.chrome.tabs.create=async x=>{made.push(x);return {id:4,status:'loading'};};
 r.chrome.tabs.update=async(id,x)=>{shown.push([id,x]);return open;};
 r.chrome.tabs.get=async()=>open;
 r.chrome.windows={update:async()=>{}};
 await openCommand(r.chrome,{requestId:'r9',target:'https://docs.google.com/spreadsheets/d/abc/edit#gid=1668908489',deadline:Date.now()+1000},e=>r.events.push(e));
 assert.equal(made.length,0,'no new tab');
 assert.deepEqual(shown[0],[7,{url:'https://docs.google.com/spreadsheets/d/abc/edit#gid=1668908489',active:true}],'the same tab goes to the place asked for');
 assert.equal(r.events.at(-1).status,'ready');
});
test('a browser started with the page is ready when its tab loads, even after the site rewrote the address',async()=>{
 // the demo of 2026-12-03: Gmail turned mail/?authuser=…#all/thread-f:1 into mail/u/0/#all/thread-f:1, the observed
 // tab was never matched and the core waited 120 s for a page that was on the screen
 const r=rig();
 const shown={id:5,windowId:1,active:true,status:'complete',url:'https://mail.google.com/mail/u/0/#all/thread-f:1'};
 r.chrome.tabs.query=async q=>q.active?[shown]:[shown];
 r.chrome.tabs.get=async()=>shown;
 await openCommand(r.chrome,{requestId:'r11',target:'https://mail.google.com/mail/?authuser=a#all/thread-f:1',observe:true,deadline:Date.now()+1000},e=>r.events.push(e));
 assert.equal(r.events.at(-1).status,'ready');
});
test('a page Daimo opened before is shown in its own tab again, though the site rewrote its address',async()=>{
 const r=rig();const made=[];const shown=[];
 const tab={id:7,windowId:2,status:'complete',url:'https://mail.google.com/mail/u/0/#all/thread-f:1'};
 r.chrome.tabs.create=async x=>{made.push(x);return {...tab,status:'loading'};};
 r.chrome.tabs.update=async(id,x)=>{shown.push([id,x]);return tab;};
 r.chrome.tabs.get=async()=>tab;
 r.chrome.tabs.query=async()=>[tab];
 r.chrome.windows={update:async()=>{}};
 const target='https://mail.google.com/mail/?authuser=a#all/thread-f:1';
 await openCommand(r.chrome,{requestId:'r12',target,deadline:Date.now()+1000},e=>r.events.push(e));
 r.update(7,{status:'complete'},tab);
 await openCommand(r.chrome,{requestId:'r13',target,deadline:Date.now()+1000},e=>r.events.push(e));
 assert.equal(made.length,1,'one tab for one page');
 assert.equal(shown.at(-1)[0],7,'the second time the same tab comes to the front');
});
const later=ms=>new Promise(r=>setTimeout(r,ms));
test('a browser started with the page: the tab that loaded before the command was read is found among all tabs, at once',async()=>{
 // the demo of 2026-12-03 11:43: Brave started with the mail, the page loaded at once, the command was read after it,
 // only the focused window's active tab was looked at, and no update came any more. No timer looks again: the tabs
 // are looked at once, all of them, and later pages come by their own events
 const r=rig();
 const shown={id:5,windowId:1,active:true,status:'complete',url:'https://mail.google.com/mail/u/0/#all/thread-f:1'};
 r.chrome.tabs.query=async q=>(q&&q.active?[]:[shown]);
 r.chrome.tabs.get=async()=>shown;
 await openCommand(r.chrome,{requestId:'r14',target:'https://mail.google.com/mail/?authuser=a#all/thread-f:1',observe:true,deadline:Date.now()+1000},e=>r.events.push(e));
 assert.equal(r.events.at(-1).status,'ready',JSON.stringify(r.events));
});
test('a browser started with the page: a tab of the page that is not in the focused window is found too',async()=>{
 const r=rig();
 const tab={id:6,windowId:3,active:false,status:'complete',url:'https://mail.google.com/mail/u/0/#all/thread-f:2'};
 r.chrome.tabs.query=async q=>(q&&q.active?[]:[tab]);
 r.chrome.tabs.get=async()=>tab;
 await openCommand(r.chrome,{requestId:'r15',target:'https://mail.google.com/mail/?authuser=a#all/thread-f:2',observe:true,deadline:Date.now()+1000},e=>r.events.push(e));
 assert.equal(r.events.at(-1).status,'ready',JSON.stringify(r.events));
});
test('observing gives up with an error at the deadline when the page never shows',async()=>{
 const r=rig();r.chrome.tabs.query=async()=>[];
 await openCommand(r.chrome,{requestId:'r16',target:'https://example.org/x',observe:true,deadline:Date.now()+300},e=>r.events.push(e));
 await later(500);
 assert.equal(r.events.at(-1).status,'error');
});
test('readiness waits by events, never by a timer that looks again',()=>{
 // the author's rule (2026-12-03): timers are forbidden where an event exists; only the command's own deadline is kept
 const code=require('fs').readFileSync(require('path').join(__dirname,'readiness.js'),'utf8');
 assert.equal(/setInterval\s*\(/.test(code),false,'no setInterval');
 assert.equal((code.match(/setTimeout\s*\(/g)||[]).length,1,'one setTimeout: the deadline of the command');
});
