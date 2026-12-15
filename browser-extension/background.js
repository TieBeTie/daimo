importScripts('tabs.js');
importScripts('readiness.js', 'web.js');

let browserName = 'chrome';
let selection = { tabId: null, text: '' };
let timer;
async function publish() {
  const tabs = await chrome.tabs.query({});
  const active = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
  const tab = active[0];
  const text = tab && selection.tabId === tab.id ? selection.text : '';
  chrome.runtime.sendNativeMessage('local.tutor.browser', {
    browser: browserName, version: chrome.runtime.getManifest().version, tabs: compactTabs(tabs),
    active: tab ? { id: tab.id, title: tab.title || '', url: tab.url || '', selection: text } : null
  }).catch(() => {});
}
function schedule() { clearTimeout(timer); timer = setTimeout(publish, 150); }
chrome.runtime.onMessage.addListener((message, sender) => {
  if (message.type === 'selection' && sender.tab) {
    chrome.tabs.query({ active: true, lastFocusedWindow: true }).then(tabs => {
      if (tabs[0]?.id !== sender.tab.id) return;
      selection = { tabId: sender.tab.id, text: String(message.text || '').slice(0, 4000) };
      schedule();
    });
  }
});
chrome.tabs.onUpdated.addListener(schedule);
chrome.tabs.onActivated.addListener(schedule);
chrome.tabs.onRemoved.addListener(schedule);
chrome.tabs.onCreated.addListener(schedule);
chrome.windows.onFocusChanged.addListener(schedule);
chrome.runtime.getBrowserInfo?.().then(info => { if (info.name.toLowerCase().includes('brave')) browserName = 'brave'; }).catch(() => {});
if (navigator.brave) browserName = 'brave';
if (navigator.userAgent.includes(' Edg/')) browserName = 'edge';
schedule();

// A native long poll sleeps until a command arrives. No repeated process launches or snapshot writes while idle.
let polling=false;
async function commands() {
  if(polling)return;
  polling=true;
  try {
    const reply=await chrome.runtime.sendNativeMessage('local.tutor.browser',{browser:browserName,poll:true});
    const emit = event => chrome.runtime.sendNativeMessage('local.tutor.browser',{browser:browserName,event}).catch(()=>{});
    // Daimo copied a new version of the extension into its folder: load it
    if (reply.command?.kind === 'reload') { chrome.runtime.reload(); return; }
    if (reply.command?.kind === 'web_search' || reply.command?.kind === 'web_fetch') {
      await emit(await runWebCommand(chrome, reply.command));
    } else if (reply.command) {
      await openCommand(chrome,reply.command,emit);
    }
    polling=false;
    setTimeout(commands,reply.command?0:1000);
  } catch(_){polling=false;setTimeout(commands,1000);}
}
commands();
// The service worker can be stopped by the browser and then nobody polls for commands: an alarm wakes it and restarts the loop.
chrome.alarms.create('tutor-poll',{periodInMinutes:0.5});
chrome.alarms.onAlarm.addListener(a=>{if(a.name==='tutor-poll')commands();});
chrome.runtime.onStartup.addListener(commands);
chrome.runtime.onInstalled.addListener(commands);
