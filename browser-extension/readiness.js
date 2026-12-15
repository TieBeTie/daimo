// One event contract for all tutor integrations: id, source, status, target, optional reason.
// The tab each page Daimo opened went into, by the address asked for: a site may rewrite the address (Gmail turns
// mail/?authuser=… into mail/u/0/…), and the same page asked again still comes back to its own tab.
const openedBy=new WeakMap();
const openedOf=api=>{if(!openedBy.has(api))openedBy.set(api,new Map());return openedBy.get(api);};
const origin=u=>{try{return new URL(u).origin;}catch(_){return "";}};
async function openCommand(api, request, emit) {
  if (!/^[a-zA-Z0-9-]+$/.test(request.requestId || '')) return;
  let tabId, loadedUrl, ended=false, timer;
  const finish=(status,reason)=>{
    if(ended)return;ended=true;clearTimeout(timer);
    api.tabs.onUpdated.removeListener(updated);api.tabs.onRemoved.removeListener(removed);
    const event={id:request.requestId,source:'browser',status,target:request.target};
    if (request.kind === 'web_search' || request.kind === 'web_fetch') {
      event.kind = request.kind;
      event.tabId = tabId;
      event.loadedUrl = loadedUrl;
    }
    if(reason)event.reason=reason;emit(event);
  };
  const loaded=tab=>{
    if(tab.status==='complete' && !tab.pendingUrl &&
      (request.tabId == null || tab.url !== request.previousUrl || tab.url === request.target)){
      loadedUrl=tab.url;
      finish(/^https?:\/\//.test(tab.url||'')?'ready':'error',
      /^https?:\/\//.test(tab.url||'')?undefined:'browser did not load an HTTP(S) page');
    }
  };
  const updated=(id,change,tab)=>{
    if(request.observe && tabId==null && (tab.url===request.target || tab.pendingUrl===request.target || (tab.active && origin(tab.url||tab.pendingUrl||"")===origin(request.target))))tabId=id;
    if(id===tabId)loaded({...tab,status:change.status||tab.status});
  };
  const removed=id=>{if(id===tabId)finish('error','tab closed before loading');};
  try {
    if(!/^https?:\/\//.test(request.target))throw Error('only HTTP(S) targets are supported');
    if(request.deadline<=Date.now())throw Error('command expired');
    // the command is taken: the core waits for ready however long the page takes to load
    if(!request.kind)await emit({id:request.requestId,source:'browser',status:'opening',target:request.target});
    api.tabs.onUpdated.addListener(updated);api.tabs.onRemoved.addListener(removed);
    timer=setTimeout(()=>finish('error','browser loading timeout'),Math.max(1,request.deadline-Date.now()));
    const tab=request.observe
      // all tabs, once: the page may have loaded, in any window, before this command was read; a later one comes by its events
      ? (all=>all.find(t=>t.url===request.target) ?? all.find(t=>origin(t.url||"")===origin(request.target)))(await api.tabs.query({}))
      : request.tabId != null
        ? await api.tabs.update(request.tabId,{url:request.target})
        : await shownOrOpened(api,request);
    if(!tab && request.observe)return;
    if(!tab)throw Error('opened browser tab was not found');
    tabId=tab.id;
    loaded(await api.tabs.get(tabId));
  } catch(e){finish('error',String(e.message||e));}
}
// A page already open (the same address up to its # part) is shown in its own tab, gone to the place asked for:
// a second tab of the same table or mail is never opened.
async function shownOrOpened(api,request){
  const page=u=>{try{const x=new URL(u);return x.origin+x.pathname+x.search;}catch(_){return u;}};
  const known=request.kind?undefined:openedOf(api).get(request.target);
  const kept=known==null?undefined:await api.tabs.get(known).catch(()=>undefined);
  const open=request.kind?undefined:kept ?? (await api.tabs.query({})).find(t=>page(t.url||'')===page(request.target));
  const tab=open
    ? await api.tabs.update(open.id,open.url===request.target?{active:true}:{url:request.target,active:true})
    : await api.tabs.create({url:request.target,active:request.active ?? true});
  if(!request.kind && tab?.id!=null)openedOf(api).set(request.target,tab.id);
  if(!request.kind && tab.windowId != null) {
    await api.windows?.update?.(tab.windowId,{focused:true});
  }
  return tab;
}
if(typeof module!=='undefined')module.exports={openCommand};
