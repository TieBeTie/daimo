// Visible pointing and local context reporting. No network or model calls.
function pointedText(text, offset) {
  const words = [...String(text).matchAll(/[\p{L}\p{N}_]+/gu)];
  return words.find(m => offset >= m.index && offset < m.index + m[0].length)?.[0] || '';
}
function freshPointer(pointer, path, now = Date.now()) {
  return pointer && pointer.path === path && now - pointer.updated < 15000 ? pointer : null;
}
function pointingView(workspace, target) {
  return ['markdown', 'canvas', 'pdf'].flatMap(type => workspace.getLeavesOfType(type))
    .map(leaf => leaf.view).find(view => view?.file && view.containerEl.contains(target));
}
function enqueueLasso(queue, event) {
  return [...queue, event].slice(-10);
}
function insideLasso(point, polygon) {
  let inside = false;
  for (let i = 0, j = polygon.length - 1; i < polygon.length; j = i++) {
    const a = polygon[i], b = polygon[j];
    if ((a.y > point.y) !== (b.y > point.y) && point.x < (b.x-a.x)*(point.y-a.y)/(b.y-a.y)+a.x) inside = !inside;
  }
  return inside;
}
function closedLoop(points) {
  if(points.length<8) return null;
  const end=points[points.length-1];
  for(let start=0;start<=points.length-8;start++) {
    const p=points[start];
    if(Math.hypot(p.x-end.x,p.y-end.y)>22) continue;
    const loop=points.slice(start);
    let area=0, distance=0;
    for(let i=0;i<loop.length;i++) {
      const a=loop[i],b=loop[(i+1)%loop.length];
      area+=a.x*b.y-b.x*a.y;distance+=Math.hypot(a.x-b.x,a.y-b.y);
    }
    const xs=loop.map(p=>p.x),ys=loop.map(p=>p.y);
    const diagonal=Math.hypot(Math.max(...xs)-Math.min(...xs),Math.max(...ys)-Math.min(...ys));
    if(Math.hypot(p.x-end.x,p.y-end.y)<=Math.min(22,diagonal*.3) && Math.abs(area)/2>120 && distance>45) return loop;
  }
  return null;
}
const fs = require("fs"), os = require("os"), path = require("path");
const { cropBox, lassoBox, pageUnder, lassoText, growToWords, padToMinimum } = require("./pdf-selection");
// the smallest crop in screen pixels: a lone "=" is widened to this around itself so that its neighbours come along
const CROP_MIN_WIDTH = 140, CROP_MIN_HEIGHT = 50;
// Screen pixels of margin around a lassoed PDF region; the crop goes to ~/.tutor-mcp/crops for the formula recognizer.
const CROP_MARGIN = 6;
// how many times the crop may grow over the words it touches (see growToWords)
const CROP_GROW_ROUNDS = 6;
// The lasso and the pointer live in every window of Obsidian: a window opened by goto is a pop-out with its own document.
function installPointer(plugin, MarkdownView) {
  installPointerIn(plugin, MarkdownView, document);
  const seen = new Set([document]);
  const hook = doc => { if (doc && !seen.has(doc)) { seen.add(doc); installPointerIn(plugin, MarkdownView, doc); } };
  plugin.registerEvent(plugin.app.workspace.on('window-open', (_win, window) => hook(window?.document)));
  plugin.app.workspace.onLayoutReady?.(() => plugin.app.workspace.iterateAllLeaves(leaf => hook(leaf.view?.containerEl?.ownerDocument)));
}
function installPointerIn(plugin, MarkdownView, document) {
  const dots = new Set();
  let last = 0, lastContext = 0, expiry, drawing = null, gesture=[], gestureView=null, cooldown=0;
  const cursor=document.createElementNS('http://www.w3.org/2000/svg','svg');cursor.classList.add('tutor-pointer-line');
  const stroke=document.createElementNS('http://www.w3.org/2000/svg','path');cursor.appendChild(stroke);
  // Fade through a soft mask; the visible stroke remains one continuous curve, without glowing segment caps.
  const mask=document.createElementNS('http://www.w3.org/2000/svg','mask');
  mask.id='tutor-trail-'+Date.now();mask.setAttribute('maskUnits','userSpaceOnUse');
  mask.setAttribute('x','-20');mask.setAttribute('y','-20');
  const maskGroup=document.createElementNS('http://www.w3.org/2000/svg','g');
  maskGroup.style.filter='blur(1.5px)';mask.appendChild(maskGroup);
  const defs=document.createElementNS('http://www.w3.org/2000/svg','defs');defs.appendChild(mask);cursor.appendChild(defs);
  stroke.setAttribute('mask',`url(#${mask.id})`);
  const maskParts=[];
  cursor.style.display='none';document.body.appendChild(cursor);
  let trail=[],animation;
  const paint=()=>{
    const now=Date.now(), lifetime=100;
    const idle=trail.length?now-trail[trail.length-1].time:Infinity;
    if(idle>=100) trail=[];
    // Keep one point before the cutoff and interpolate the tail every animation frame.
    // Dropping complete segments made the tail jump between mouse events.
    while(trail.length>2 && trail[1].time<now-lifetime) trail.shift();
    const points=trail.slice();
    if(points.length>1 && points[0].time<now-lifetime) {
      const a=points[0],b=points[1],t=Math.min(1,(now-lifetime-a.time)/Math.max(1,b.time-a.time));
      points[0]={x:a.x+(b.x-a.x)*t,y:a.y+(b.y-a.y)*t};
    }
    let d='';
    const segments=[];
    if(points.length>1) {
      d=`M ${points[0].x} ${points[0].y}`;
      let start=points[0];
      for(let i=1;i<points.length-1;i++) {
        const p=points[i],next=points[i+1];
        const end={x:(p.x+next.x)/2,y:(p.y+next.y)/2};
        const curve=` Q ${p.x} ${p.y} ${end.x} ${end.y}`;
        segments.push({d:`M ${start.x} ${start.y}${curve}`,time:trail[i].time});
        d+=curve;start=end;
      }
      const end=points[points.length-1],line=` L ${end.x} ${end.y}`;
      segments.push({d:`M ${start.x} ${start.y}${line}`,time:trail[trail.length-1].time});d+=line;
    }
    stroke.setAttribute('d',d);
    mask.setAttribute('width',String(document.documentElement.clientWidth+40));
    mask.setAttribute('height',String(document.documentElement.clientHeight+40));
    segments.forEach((segment,i)=>{
      if(!maskParts[i]) {
        const part=document.createElementNS('http://www.w3.org/2000/svg','path');
        part.setAttribute('fill','none');part.setAttribute('stroke','white');part.setAttribute('stroke-width','18');
        maskGroup.appendChild(part);maskParts[i]=part;
      }
      const remaining=Math.max(0,1-(now-segment.time)/lifetime);
      maskParts[i].setAttribute('d',segment.d);
      maskParts[i].setAttribute('opacity',String(remaining*remaining*(3-2*remaining)));
    });
    for(let i=segments.length;i<maskParts.length;i++) maskParts[i].setAttribute('d','');
    animation=document.defaultView.requestAnimationFrame(paint);
  };
  animation=document.defaultView.requestAnimationFrame(paint);
  const viewAt = target => pointingView(plugin.app.workspace, target);
  const pageOf = (view, node) => view.getViewType?.() === 'pdf'
    ? (Number(node?.parentElement?.closest?.('.page')?.getAttribute('data-page-number')) || null) : null;
  // The page canvas pixels under the lasso, saved as a PNG for the formula recognizer; the path goes with the lasso.
  const cropPdf = (pageEl, rects) => {
    try {
      const canvas = pageEl?.querySelector('canvas');
      if (!canvas) return null;
      const r = canvas.getBoundingClientRect();
      const box = cropBox({left:r.left,top:r.top,width:r.width,height:r.height}, {width:canvas.width,height:canvas.height},
        {left:Math.min(...rects.map(x=>x.left)),top:Math.min(...rects.map(x=>x.top)),right:Math.max(...rects.map(x=>x.right)),bottom:Math.max(...rects.map(x=>x.bottom))}, CROP_MARGIN);
      if (!box) return null;
      const out = document.createElement('canvas'); out.width = box.sw; out.height = box.sh;
      out.getContext('2d').drawImage(canvas, box.sx, box.sy, box.sw, box.sh, 0, 0, box.sw, box.sh);
      const old = path.join(os.homedir(), '.tutor-mcp'); const now = path.join(process.env.LOCALAPPDATA || '', 'Daimo'), before = path.join(process.env.LOCALAPPDATA || '', 'Tutor'); const dir = path.join(fs.existsSync(old) || !process.env.LOCALAPPDATA ? old : (!fs.existsSync(now) && fs.existsSync(before) ? before : now), 'crops'); fs.mkdirSync(dir, {recursive:true});
      const file = path.join(dir, `${Date.now()}.png`);
      fs.writeFileSync(file, Buffer.from(out.toDataURL('image/png').split(',')[1], 'base64'));
      return file;
    } catch (_) { return null; }
  };
  // `at`: how far down the page the circled area lies, 0 (top) to 1 (bottom); it tells equal formulas of a page apart
  const remember = (view, text, page = null, image = null, at = null) => {
    plugin.pointer = text ? {path:plugin.app.vault.adapter.getFullPath(view.file.path), text:text.slice(0,300), line:null, ...(page ? {page} : {}), ...(image ? {image} : {}), ...(at !== null ? {at} : {}), kind:'lasso', updated:Date.now()} : null;
    if (plugin.pointer) plugin.lassoQueue = enqueueLasso(plugin.lassoQueue || [], {...plugin.pointer, id: `${Date.now()}-${Math.random().toString(36).slice(2)}`});
    plugin.report(view);
    clearTimeout(expiry);
    expiry = setTimeout(() => { plugin.pointer = null; plugin.report(); }, 15000);
  };
  plugin.registerDomEvent(document, 'mousedown', event => {
    if (!event.altKey || event.button !== 0) return;
    const view = viewAt(event.target);
    if (!view) return;
    event.preventDefault(); event.stopPropagation();
    const svg = document.createElementNS('http://www.w3.org/2000/svg','svg');
    svg.classList.add('tutor-lasso');
    const shape = document.createElementNS('http://www.w3.org/2000/svg','polyline');
    svg.appendChild(shape); document.body.appendChild(svg);
    drawing = {view, svg, shape, points:[{x:event.clientX,y:event.clientY}]};
  }, true);
  const finish = event => {
    if (!drawing) return;
    event.preventDefault(); event.stopPropagation();
    const d = drawing; drawing = null;
    const texts = [];
    const marked=[];
    const hit = rect => rect.width && rect.height && insideLasso({x:rect.left+rect.width/2,y:rect.top+rect.height/2}, d.points);
    const mark = rect => {
      marked.push(rect);
    };
    const pages = new Map(), pageEls = new Map();
    const content = d.view.getViewType?.() === 'canvas' ? d.view.containerEl
      : d.view.containerEl.querySelector('.markdown-preview-view, .markdown-source-view') || d.view.containerEl;
    for (const math of content.querySelectorAll('.math')) {
      const glyphs=plugin.glyphs([math]);
      if(glyphs.length) {
        const selected=glyphs.filter(g=>hit(g.el.getBoundingClientRect()));
        if(selected.length) {
          texts.push(selected.map(g=>String.fromCodePoint(parseInt(g.code,16)).normalize('NFKC')).join(''));
          selected.forEach(g=>mark(g.el.getBoundingClientRect()));
        }
      } else {
        const rect=math.getBoundingClientRect();
        if(hit(rect)) { texts.push((math.querySelector('mjx-assistive-mml')||math).textContent.trim());mark(rect); }
      }
    }
    const walker=document.createTreeWalker(content, NodeFilter.SHOW_TEXT);
    let node;
    while ((node=walker.nextNode())) {
      if(node.parentElement?.closest('.math, .cm-gutter, script, style')) continue;
      for(const word of node.textContent.matchAll(/\S+/g)) {
        const range=document.createRange(); range.setStart(node,word.index);range.setEnd(node,word.index+word[0].length);
        for(const rect of range.getClientRects()) if(hit(rect)){
          texts.push(word[0]);mark(rect);
          const page=pageOf(d.view,node);if(page) { pages.set(page,(pages.get(page)||0)+1); pageEls.set(page,node.parentElement.closest('.page')); }
          break;
        }
      }
    }
    // A lasso over a PDF always crops the circled area: an "=", a figure or a rasterised formula has no text layer.
    let page = Array.from(pages).sort((a,b)=>b[1]-a[1])[0]?.[0] || null, image = null, frameHost = null, at = null;
    if(d.view.getViewType?.() === 'pdf') {
      const box = lassoBox(d.points);
      const pageEl = page ? pageEls.get(page) : pageUnder(d.view.containerEl, box);
      if(pageEl && box) {
        page = page || Number(pageEl.getAttribute('data-page-number')) || null;
        frameHost = pageEl;
        const words = [...pageEl.querySelectorAll('.textLayer span')].map(el => el.getBoundingClientRect()).filter(r => r.width && r.height);
        const whole = padToMinimum(growToWords(box, [...words, ...marked], CROP_GROW_ROUNDS), CROP_MIN_WIDTH, CROP_MIN_HEIGHT);
        image = cropPdf(pageEl, [whole]);
        const pageBox = pageEl.getBoundingClientRect();
        if(pageBox.height) at = Math.min(1, Math.max(0, ((whole.top + whole.bottom) / 2 - pageBox.top) / pageBox.height));
        // the frame shown is the same big rectangle that is cropped: the loop's box, the words' box, grown together
        if(image) marked.push({left:whole.left,top:whole.top,right:whole.right,bottom:whole.bottom,width:whole.right-whole.left,height:whole.bottom-whole.top});
      }
    }
    if(marked.length) {
      const left=Math.min(...marked.map(r=>r.left))-3,top=Math.min(...marked.map(r=>r.top))-3;
      const right=Math.max(...marked.map(r=>r.right))+3,bottom=Math.max(...marked.map(r=>r.bottom))+3;
      const el=document.createElement('div');el.className='tutor-lasso-hit';
      Object.assign(el.style,{left:left+'px',top:top+'px',width:(right-left)+'px',height:(bottom-top)+'px'});
      // the frame lives inside what moves under it (a PDF page, the notes scroller, the canvas), so it moves with it
      const canvas = d.view.getViewType?.() === 'canvas' ? d.view.containerEl.querySelector('.canvas') : null;
      const host = frameHost || canvas || d.view.containerEl.querySelector('.markdown-preview-view, .cm-scroller');
      if(host) {
        const origin = host.getBoundingClientRect();
        // a canvas is scaled: its pixels are screen pixels divided by the zoom
        const zoom = canvas ? (new DOMMatrix(getComputedStyle(canvas).transform).a || 1) : 1;
        if(getComputedStyle(host).position === 'static') host.style.position = 'relative';
        Object.assign(el.style,{
          position:'absolute',
          left:((left-origin.left)/zoom - host.clientLeft + (canvas ? 0 : host.scrollLeft))+'px',
          top:((top-origin.top)/zoom - host.clientTop + (canvas ? 0 : host.scrollTop))+'px',
          width:((right-left)/zoom)+'px',height:((bottom-top)/zoom)+'px'});
      }
      (host || document.body).appendChild(el);dots.add(el);setTimeout(()=>{el.remove();dots.delete(el);},6000);
    }
    remember(d.view, lassoText(texts, !!image), page, image, at);
    d.points.push(d.points[0]);d.shape.setAttribute('points',d.points.map(p=>`${p.x},${p.y}`).join(' '));
    d.svg.remove();
  };
  plugin.registerDomEvent(document, 'mouseup', finish, true);
  const move = event => {
    if(drawing) {
      drawing.points.push({x:event.clientX,y:event.clientY});
      drawing.shape.setAttribute('points',drawing.points.map(p=>`${p.x},${p.y}`).join(' '));
      return;
    }
    if (Date.now() - last < 12) return;
    last = Date.now();
    const target = event.target;
    if (!target?.closest) return;
    const view = viewAt(target);
    const onCanvas = view?.getViewType?.() === 'canvas' || view?.getViewType?.() === 'pdf';
    if (!view || (!onCanvas && !target.closest('.markdown-preview-view, .markdown-source-view'))) { cursor.style.display='none';gesture=[];return; }
    cursor.style.display='block';
    trail.push({x:event.clientX,y:event.clientY,time:Date.now()});
    if(gestureView!==view) gesture=[];
    gestureView=view;
    gesture.push({x:event.clientX,y:event.clientY,time:Date.now()});
    gesture=gesture.filter(p=>Date.now()-p.time<3000);
    const loop=Date.now()>cooldown && closedLoop(gesture);
    if(loop) {
      const svg=document.createElementNS('http://www.w3.org/2000/svg','svg');svg.classList.add('tutor-lasso');
      const shape=document.createElementNS('http://www.w3.org/2000/svg','polyline');svg.appendChild(shape);document.body.appendChild(svg);
      drawing={view,svg,shape,points:loop};
      finish({preventDefault(){},stopPropagation(){}});
      gesture=[];cooldown=Date.now()+1800;
      return;
    }
    if(plugin.pointer?.kind==='lasso' && Date.now()-plugin.pointer.updated<15000) return;
    // Visual frames run independently; reporting context must not write a file on every frame.
    if(Date.now()-lastContext<100) return;
    lastContext=Date.now();
    const file = plugin.app.vault.adapter.getFullPath(view.file.path);
    let text = '', line = null;
    const renderedMath=target.closest('.math');
    if(renderedMath) {
      const glyph=plugin.glyphs([renderedMath]).find(g=>{
        const r=g.el.getBoundingClientRect();return event.clientX>=r.left&&event.clientX<=r.right&&event.clientY>=r.top&&event.clientY<=r.bottom;
      });
      if(glyph) text=String.fromCodePoint(parseInt(glyph.code,16)).normalize('NFKC');
    }
    const cm = view.editor?.cm;
    if (!text && view.getMode?.() === 'source' && cm?.posAtCoords) {
      const pos = cm.posAtCoords({ x: event.clientX, y: event.clientY });
      if (pos != null) {
        const row = cm.state.doc.lineAt(pos);
        text = pointedText(row.text, pos - row.from) || row.text.trim().slice(0, 300);
        line = row.number;
      }
    }
    if (!text) {
      // Rendered math is reported as an expression rather than inventing the exact symbol hit.
      const math = target.closest('.math');
      if (math) text = (math.querySelector('mjx-assistive-mml') || math).textContent.trim().slice(0, 300);
      else {
        const range = document.caretRangeFromPoint?.(event.clientX, event.clientY);
        if (range?.startContainer.nodeType === 3 && view.containerEl.contains(range.startContainer)) {
          text = pointedText(range.startContainer.textContent, range.startOffset);
        }
      }
    }
    const hoverPage = pageOf(view, target);
    plugin.pointer = text ? { path: file, text, line, ...(hoverPage ? { page: hoverPage } : {}), updated: Date.now() } : null;
    plugin.report(view);
    clearTimeout(expiry);
    expiry = setTimeout(() => { plugin.pointer = null; plugin.report(); }, 15000);
  };
  plugin.registerDomEvent(document, 'mousemove', move);
  plugin.registerDomEvent(document,'mouseleave',()=>{cursor.style.display='none';gesture=[];});
  plugin.register(() => { clearTimeout(expiry);document.defaultView.cancelAnimationFrame(animation);cursor.remove();drawing?.svg.remove();dots.forEach(d => d.remove()); });
}
module.exports = { pointedText, freshPointer, pointingView, insideLasso, closedLoop, enqueueLasso, installPointer };
