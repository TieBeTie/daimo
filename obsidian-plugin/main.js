// Reports the active Obsidian note to a local state file. Nothing leaves the machine from here.
const { Plugin, MarkdownView, Notice, renderMath, loadMathJax } = require("obsidian");
const fs = require("fs");
const os = require("os");
const path = require("path");

// the one place Daimo keeps its own data, the same choice as core state.rs: ~/.tutor-mcp of the first installs, else
// %LOCALAPPDATA%\Daimo, or the folder Tutor an installation up to 0.1.45 left there
const OLD_STATE_DIR = path.join(os.homedir(), ".tutor-mcp");
const stateIn = (local) => { const [now, before] = [path.join(local, "Daimo"), path.join(local, "Tutor")]; return !fs.existsSync(now) && fs.existsSync(before) ? before : now; };
const STATE_DIR = fs.existsSync(OLD_STATE_DIR) || !process.env.LOCALAPPDATA ? OLD_STATE_DIR : stateIn(process.env.LOCALAPPDATA);
const STATE_FILE = path.join(STATE_DIR, "active.json");
const PDF_OPEN_FILE = path.join(STATE_DIR, "pdf-open");
// How long the frame stays around the place the tutor points at (styles.css gives it its look).
const FRAME_MS = 4000;
// How far the frame stands off the thing it surrounds, in pixels.
const FRAME_PAD = 6;
// And off a piece of a formula: its neighbours stand a few pixels away.
const PIECE_PAD = 3;
// «All the X on the line» frames at most this many of them.
const PIECES_MAX = 6;
// What stands inside the frame is magnified, as through a lens, and only just: by this share at most.
const ZOOM = 0.012;
// How far, in pixels, a magnified thing may grow upwards and downwards. A tall block is magnified less.
const GROW = 5;
// A frame the tutor holds while it speaks goes this long after the speech has ended, and after HOLD_MAX_MS at the
// latest. The voice loop says that the speech has ended by writing to RELEASE_FILE: a link would bring Obsidian to
// the front, over the editor I am typing in.
const TAIL_MS = 4000;
const HOLD_MAX_MS = 90000;
const RELEASE_FILE = path.join(STATE_DIR, "release");
// Daimo names here the version it copied into the plugin's folder (core plugin_update.rs): a version other than the
// one running loads the new files, with no trip to Obsidian's settings.
const RELOAD_FILE = path.join(STATE_DIR, "obsidian-reload.json");

module.exports = class ActiveTabReporter extends Plugin {
  onload() {
    this.windowFile = path.join(STATE_DIR, `window-obsidian-${process.pid}.json`);
    const windowHeartbeat = setInterval(() => this.reportWindow(), 10000);
    this.register(() => { clearInterval(windowHeartbeat); try { fs.unlinkSync(this.windowFile); } catch (_) {} });
    this.frames = [];
    const pointerPath = this.app.vault.adapter.getFullPath(this.app.vault.configDir + "/plugins/" + this.manifest.id + "/pointer.js");
    if (require.cache) delete require.cache[typeof require.resolve === "function" ? require.resolve(pointerPath) : pointerPath];
    this.pointerHelpers = require(pointerPath);
    this.pointerHelpers.installPointer(this, MarkdownView);
    const fitPath = this.app.vault.adapter.getFullPath(this.app.vault.configDir + "/plugins/" + this.manifest.id + "/canvas-fit.js");
    if (require.cache) delete require.cache[typeof require.resolve === "function" ? require.resolve(fitPath) : fitPath];
    require(fitPath).installCanvasFit(this);
    this.canvasHelpers = require(this.app.vault.adapter.getFullPath(this.app.vault.configDir + "/plugins/" + this.manifest.id + "/canvas-goto.js"));
    const pdfHelpers = require(this.app.vault.adapter.getFullPath(this.app.vault.configDir + "/plugins/" + this.manifest.id + "/pdf-selection.js"));
    this.pdfSelection = pdfHelpers.pdfSelection;
    this.pdfOpen = pdfHelpers.pdfOpen;
    this.letting = [];
    const schedule = () => {
      clearTimeout(this.timer);
      this.timer = setTimeout(() => this.report(), 300);
    };
    this.registerEvent(this.app.workspace.on("active-leaf-change", schedule));
    this.registerEvent(this.app.workspace.on("file-open", schedule));
    // the core keeps its formula recognizer on the video card while a PDF is open: this file says "1" or "0"
    const reportPdfOpen = () => {
      const open = this.pdfOpen(this.app.workspace) ? "1" : "0";
      if (open === this.lastPdfOpen) return;
      this.lastPdfOpen = open;
      fs.mkdirSync(STATE_DIR, { recursive: true });
      fs.writeFileSync(PDF_OPEN_FILE, open);
    };
    this.registerEvent(this.app.workspace.on("layout-change", reportPdfOpen));
    this.register(() => { try { fs.writeFileSync(PDF_OPEN_FILE, "0"); } catch (_) {} });
    this.app.workspace.onLayoutReady(reportPdfOpen);
    this.registerDomEvent(document, "keyup", schedule);
    this.registerDomEvent(document, "mouseup", schedule);
    this.app.workspace.onLayoutReady(schedule);
    // obsidian://tutor-goto?path=<absolute path>&line=200[&end=205]: shows the note at the line (or the range) and
    // puts a frame around it, so that "look at line 200" is a place on the screen, not a description.
    // lines=200,210-212 frames several places at once. keep=1 leaves the frames that are up, otherwise the new ones
    // take their place. hold=1 keeps the frames up until the speech about them has ended (RELEASE_FILE).
    // pieces=["X","\\cos\\varphi"] (JSON, TeX) frames those pieces of the formula on the lines instead of the lines.
    // places=[{"lines":"520","pieces":[["X",2],["Y","all"]]},{"lines":"521","pieces":[]}] (JSON) names different
    // pieces on different lines: with a piece goes which of several equal ones is meant, or "all".
    this.registerObsidianProtocolHandler("tutor-goto", (params) => this.goto(params));
    const release = () => {
      if (!this.frames.length) return;
      this.log("speech ended, " + this.frames.length + " frame(s) released");
      this.frames.forEach((f) => f.release());
    };
    fs.watchFile(RELEASE_FILE, { interval: 300 }, release);
    this.register(() => fs.unwatchFile(RELEASE_FILE, release));
    const clearFile = path.join(STATE_DIR, "clear-frames");
    const clear = () => this.clearFrame(true);
    fs.watchFile(clearFile, { interval: 100 }, clear);
    this.register(() => fs.unwatchFile(clearFile, clear));
    // A link opened by the system reaches one Obsidian window, whichever it picks, even when it names another vault.
    // That window hands the request on through a file named after the vault; the window of that vault picks it up.
    this.forwardFile = (vault) => path.join(STATE_DIR, "goto-for-" + String(vault).replace(/[^\w.-]+/g, "_") + ".json");
    const mine = this.forwardFile(this.app.vault.getName());
    const forwarded = () => {
      try {
        const params = JSON.parse(fs.readFileSync(mine, "utf8"));
        if (params.deadline ? Date.now()<params.deadline : Date.now() - params.sentAt < 10000) this.goto({ ...params, forwarded: true });
      } catch (e) {
        /* nothing to do: the file is gone or half written */
      }
    };
    fs.watchFile(mine, { interval: 100 }, forwarded);
    this.register(() => fs.unwatchFile(mine, forwarded));
    if(fs.existsSync(mine))forwarded();
    // obsidian://tutor-reload: the plugin switches itself off and on, which makes Obsidian read main.js from the
    // disk again. An update then needs neither a restart of Obsidian nor a trip to its settings.
    this.registerObsidianProtocolHandler("tutor-reload", () => this.reload());
    const reloadIfAsked = () => this.reloadIfAsked();
    fs.watchFile(RELOAD_FILE, { interval: 300 }, reloadIfAsked);
    this.register(() => fs.unwatchFile(RELOAD_FILE, reloadIfAsked));
    this.log("plugin loaded, version " + this.manifest.version);
  }

  onunload() {
    clearTimeout(this.timer);
    this.clearFrame(true);
  }

  log(message) {
    try {
      fs.mkdirSync(STATE_DIR, { recursive: true });
      fs.appendFileSync(path.join(STATE_DIR, "obsidian-plugin.log"), new Date().toISOString() + " " + message + "\n");
    } catch (e) {
      /* the log must never break the plugin */
    }
  }

  // the version Daimo asks for, when it is not this one: the plugin loads itself again (reload.js)
  reloadIfAsked() {
    const helper = this.app.vault.adapter.getFullPath(this.app.vault.configDir + "/plugins/" + this.manifest.id + "/reload.js");
    if (require.cache) delete require.cache[typeof require.resolve === "function" ? require.resolve(helper) : helper];
    let asked = "";
    try { asked = fs.readFileSync(RELOAD_FILE, "utf8"); } catch (e) { return; }
    if (!require(helper).due(asked, this.manifest.version)) return;
    this.log("Daimo asks for version " + asked.trim() + ", running " + this.manifest.version);
    this.reload();
  }

  async reload() {
    const plugins = this.app.plugins;
    const id = this.manifest.id;
    this.log("reloading on request");
    await plugins.disablePlugin(id);
    if (plugins.loadManifests) await plugins.loadManifests(); // the version in manifest.json may have changed too
    await plugins.enablePlugin(id);
  }

  // One move of a view for notes, canvases and code: the value goes from `from` to `to` in this.scrollMs milliseconds
  // (config key scroll_ms of the tutor; 0 or none is a jump), slowing down at the end. A newer move replaces the
  // one that is still running.
  glide(from, to, apply) {
    const ms = Number(this.scrollMs) || 0;
    cancelAnimationFrame(this.glideFrame);
    if (ms <= 0 || from === to) return apply(to);
    const t0 = performance.now();
    const step = (now) => {
      const k = Math.min((now - t0) / ms, 1);
      apply(from + (to - from) * (1 - Math.pow(1 - k, 3)));
      if (k < 1) this.glideFrame = requestAnimationFrame(step);
    };
    this.glideFrame = requestAnimationFrame(step);
  }

  // Runs `jump` (the view's own instant scroll), and plays the same move as a glide instead: where the view landed is
  // read, the view goes back and glides there.
  glideScroller(scroller, jump) {
    const from = scroller.scrollTop;
    jump();
    const to = scroller.scrollTop;
    if (to === from) return;
    scroller.scrollTop = from;
    this.glide(from, to, (y) => (scroller.scrollTop = y));
  }

  // The canvas moves only as far as the card comes into view and keeps its zoom; zooming to the card (the old way)
  // resized the whole canvas under my eyes.
  bringIntoView(canvas, node) {
    try {
      if (typeof canvas.panIntoView !== "function") return canvas.zoomToBbox(node.getBBox());
      const [x0, y0] = [canvas.tx, canvas.ty];
      canvas.panIntoView(node.getBBox());
      const [x1, y1] = [canvas.tx, canvas.ty];
      if (typeof canvas.setViewport !== "function" || !Number.isFinite(x0 + y0 + x1 + y1) || (x0 === x1 && y0 === y1)) return;
      canvas.setViewport(x0, y0, canvas.tZoom);
      this.glide(0, 1, (k) => canvas.setViewport(x0 + (x1 - x0) * k, y0 + (y1 - y0) * k, canvas.tZoom));
    } catch (e) {
      this.log("canvas could not bring the card into view: " + e);
    }
  }

  // A new tab of the main window of Obsidian, whatever window is in front: the window the core places and raises is
  // the main one, so a note in a window of its own would be out of its reach (the person's choice of 1.12).
  tabLeaf() {
    const ws = this.app.workspace;
    const main = ws.getMostRecentLeaf(ws.rootSplit);
    if (main) ws.setActiveLeaf(main, { focus: false });
    return ws.getLeaf("tab");
  }

  async goto(params) {
    if (params.vault && params.vault !== this.app.vault.getName()) return this.showTarget(params);
    try {
      // a link that started Obsidian comes before its tabs exist ("No tab group found"): it waits for the layout,
      // so the core hears one ready, not an error and a retry
      // the command is taken: the core waits for ready however long Obsidian takes to start
      this.commandEvent(params, 'opening');
      await new Promise(resolve => this.app.workspace.onLayoutReady(resolve));
      await this.showTarget(params);
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      const places=params.places?JSON.parse(params.places):[];
      if(places.length) {
        for(let i=0;i<100 && (!this.frames.length || this.frames.some(f=>!f.optional&&!f.rect));i++)
          await new Promise(resolve=>setTimeout(resolve,20));
        if(!this.frames.length || this.frames.some(f=>!f.optional&&!f.rect))throw Error('requested highlight was not rendered');
      }
      this.commandEvent(params, 'ready');
    } catch (e) {
      this.log('ERROR ' + (e.stack || e));
      this.commandEvent(params, 'error', String(e.message || e));
    }
  }

  commandEvent(params, status, reason) {
    if (!/^[a-zA-Z0-9-]+$/.test(params.requestId || '')) return;
    const event = {id:params.requestId,source:'obsidian',status,target:params.path};
    if (reason) event.reason=reason;
    fs.mkdirSync(STATE_DIR,{recursive:true});
    fs.writeFileSync(path.join(STATE_DIR,`command-event-${event.id}.json`),JSON.stringify(event));
  }

  async showTarget(params) {
    try {
      this.scrollMs = params.scrollMs;
      this.log("tutor-goto " + JSON.stringify(params) + " handled by vault " + this.app.vault.getName() + " at " + this.app.vault.adapter.getBasePath());
      if (params.vault && !params.forwarded && params.vault !== this.app.vault.getName()) {
        this.log("not my vault (" + this.app.vault.getName() + "), handed on to " + params.vault);
        fs.mkdirSync(STATE_DIR, { recursive: true });
        fs.writeFileSync(this.forwardFile(params.vault), JSON.stringify({ ...params, sentAt: Date.now() }));
        return;
      }
      if (params.forwarded) {
        // the window that took the link came to the front: the window of the vault it was meant for takes the front back
        try {
          const win = require("electron").remote.getCurrentWindow();
          win.show();
          win.focus();
        } catch (e) {
          window.focus();
        }
      }
      const want = String(params.path || "").replace(/\\/g, "/").toLowerCase();
      const file = this.app.vault
        .getFiles()
        .find((f) => this.app.vault.adapter.getFullPath(f.path).replace(/\\/g, "/").toLowerCase() === want);
      if (!file) {
        this.log("no such note in the vault: " + want);
        new Notice("tutor-goto: no such note in the vault");
        throw new Error('no such note in the vault: ' + want);
      }
      if (file.extension === "canvas") return await this.gotoCanvas(file, params);
      if(['png','jpg','jpeg','svg','gif','pdf'].includes(file.extension)) {
        // a PDF takes its page from the place: [[goto: obsidian | vault | Name.pdf:2]] opens page 2; nothing is framed in it
        let page = 0;
        try { page = parseInt(String(JSON.parse(params.places || "[]")[0]?.lines || "").split(/[,-]/)[0], 10) || 0; } catch (e) { page = 0; }
        params.places = undefined;
        // the window that already shows this file is reused, so a second goto to the same lecture opens no new window
        let leaf = null;
        this.app.workspace.iterateRootLeaves((l) => { if (!leaf && l.view && l.view.file && l.view.file.path === file.path) leaf = l; });
        if (!leaf) leaf = this.tabLeaf();
        await leaf.openFile(file, page ? { eState: { subpath: "#page=" + page } } : undefined);
        this.app.workspace.setActiveLeaf(leaf,{focus:true});return;
      }
      // Never replace what is on the screen: the tab that already shows this note is reused, otherwise a new tab
      // opens. A note that is already open is not opened again, so it stays in the view I read it in: reading view
      // stays reading view, and nothing I have scrolled or folded is reset.
      // A tab Obsidian has not loaded yet (a minimized window, a tab behind others) holds a deferred view, not a
      // MarkdownView: its state still names the file, so it is loaded and reused, not doubled by a new tab.
      let leaf = null;
      this.app.workspace.iterateRootLeaves((l) => {
        if (leaf) return;
        if (l.view instanceof MarkdownView && l.view.file && l.view.file.path === file.path) leaf = l;
        else if (l.getViewState?.()?.type === "markdown" && l.getViewState().state?.file === file.path) leaf = l;
      });
      if (leaf && !(leaf.view instanceof MarkdownView)) await leaf.loadIfDeferred?.();
      // which way it went is kept, so a note that shows up twice can be traced to its cause
      this.log((leaf ? "tab reused: " : "new tab opened: ") + file.path);
      if (!leaf) {
        leaf = this.tabLeaf();
        await leaf.openFile(file);
      }
      const view = leaf.view;
      if (!(view instanceof MarkdownView)) {
        this.log("the opened view is not a markdown view: " + (view && view.getViewType()));
        throw new Error('opened view is not a markdown view');
      }
      const last = view.getViewData().split("\n").length - 1;
      const line = (n) => Math.min(Math.max(parseInt(n, 10) - 1, 0), last);
      const rangesOf = (lines) =>
        String(lines)
          .split(",")
          .map((s) => s.trim().match(/^(\d+)(?:-(\d+))?$/))
          .filter(Boolean)
          .map((m) => [line(m[1]), Math.max(line(m[2] || m[1]), line(m[1]))]);
      // A piece of a formula is named in TeX and found by what it looks like: MathJax draws it, and the characters
      // it draws are looked for among the characters drawn on the lines. «All of them» is the first, the second
      // and so on, each with its own frame; those that are not there are never shown.
      const piecesOf = (list) =>
        (list || []).flatMap((p) => {
          const [tex, pick] = Array.isArray(p) ? p : [p, 1];
          const codes = this.glyphs([renderMath(String(tex), false)]).map((g) => g.code);
          if (!codes.length) return [];
          if (pick !== "all") return [{ tex, codes, pick: Math.max(parseInt(pick, 10) || 1, 1) }];
          return Array.from({ length: PIECES_MAX }, (_, k) => ({ tex, codes, pick: k + 1, optional: k > 0 }));
        });
      let places = [];
      try {
        const named = params.places
          ? JSON.parse(params.places)
          : [{ lines: params.lines || params.line + (params.end ? "-" + params.end : ""), pieces: params.pieces ? JSON.parse(params.pieces) : [] }];
        places = named.map((p) => ({ ranges: rangesOf(p.lines), pieces: piecesOf(p.pieces) })).filter((p) => p.ranges.length);
      } catch (e) {
        this.log("places not understood: " + e);
      }
      const ranges = places.flatMap((p) => p.ranges);
      if (!ranges.length) {
        this.log("no lines named");
        this.app.workspace.setActiveLeaf(leaf, { focus: true });
        if (params.places && JSON.parse(params.places).length) throw new Error('no valid lines named');
        return;
      }
      this.app.workspace.setActiveLeaf(leaf, { focus: true });
      if (!params.keep) this.clearFrame(true);
      else if (params.hold) this.frames.forEach((f) => f.hold());
      const mode = view.getMode();
      let unfolded = 0;
      let first = true;
      for (const place of places) {
        for (const [from, to] of place.ranges) {
          unfolded += this.unfoldAround(view, from, to);
          for (const piece of place.pieces.length ? place.pieces : [null]) {
            const key = file.path + ":" + from + "-" + to + (piece ? " " + piece.tex + " " + piece.pick : "");
            if (this.frames.some((f) => f.key === key)) continue; // this place is framed already
            // the view goes to the first place named, and only when that place is not on the screen as it is
            const opts = { key, hold: !!params.hold, scroll: first, piece };
            first = false;
            if (mode === "preview") this.showInReading(view, from, to, opts);
            else this.showInEditor(view, from, to, opts);
          }
        }
      }
      const opened = unfolded ? ", " + unfolded + " fold(s) opened" : "";
      const named = ranges.map(([from, to]) => from + 1 + "-" + (to + 1)).join(", ");
      this.log("done: " + file.path + " lines " + named + ", " + mode + " view" + opened + ", " + this.frames.length + " frame(s) up");
    } catch (e) {
      this.log("ERROR " + ((e && e.stack) || e));
      new Notice("tutor-goto failed: " + e);
      throw e;
    }
  }

  // Places of a canvas card. The lines are the lines of the card's text; the card is named by `card` (its id), else
  // it is the only text card, or the first that has the lines. The card is cut into the blocks the reading renderer
  // draws (canvas-goto.js), the frame goes around the drawn blocks that hold the lines, and a piece of a formula is
  // found among them like in a note. The frame lives in the canvas wrapper, which is not scaled by the canvas zoom.
  async gotoCanvas(file, params) {
    let leaf = null;
    this.app.workspace.iterateRootLeaves((l) => {
      if (!leaf && l.view && l.view.getViewType() === "canvas" && l.view.file && l.view.file.path === file.path) leaf = l;
    });
    if (!leaf) {
      leaf = this.tabLeaf();
      await leaf.openFile(file);
    }
    const canvas = leaf.view.canvas;
    for (let i = 0; i < 40 && !(canvas && canvas.nodes && canvas.nodes.size); i++) await new Promise((r) => setTimeout(r, 100));
    if (!canvas || !canvas.nodes) throw new Error("canvas not ready: " + file.path);
    const named = params.places
      ? JSON.parse(params.places)
      : [{ lines: params.lines || params.line + (params.end ? "-" + params.end : ""), pieces: params.pieces ? JSON.parse(params.pieces) : [] }];
    const rangesOf = (lines) =>
      String(lines)
        .split(",")
        .map((s) => s.trim().match(/^(\d+)(?:-(\d+))?$/))
        .filter(Boolean)
        .map((m) => [parseInt(m[1], 10) - 1, parseInt(m[2] || m[1], 10) - 1]);
    await loadMathJax(); // a window that has drawn no formula yet has no MathJax: renderMath needs it
    const texts = [...canvas.nodes.values()].filter((n) => n.getData().type === "text");
    const wantLast = Math.max(0, ...named.flatMap((p) => rangesOf(p.lines).map((r) => r[1])));
    if (params.card && !canvas.nodes.has(params.card)) throw new Error('no such canvas card: ' + params.card);
    const node = (params.card && canvas.nodes.get(params.card)) ||
      (texts.length === 1 ? texts[0] : texts.find((n) => n.getData().text.split("\n").length > wantLast)) || texts[0];
    if (!node) throw new Error("canvas card not found in " + file.path);
    // a card far from the screen is not drawn yet: the canvas goes to it first, then its content is waited for
    if (!node.contentEl || !node.contentEl.querySelector(".markdown-preview-sizer")) {
      this.bringIntoView(canvas, node);
      for (let i = 0; i < 30 && !(node.contentEl && node.contentEl.querySelector(".markdown-preview-sizer")); i++) await new Promise((r) => setTimeout(r, 100));
    }
    if (!node.contentEl) throw new Error("canvas card is not drawn: " + node.id);
    const blocks = this.canvasHelpers.blocksOf(node.getData().text);
    this.app.workspace.setActiveLeaf(leaf, { focus: true });
    if (!params.keep) this.clearFrame(true);
    else if (params.hold) this.frames.forEach((f) => f.hold());
    const view = canvas.wrapperEl;
    const box = node.nodeEl.getBoundingClientRect();
    const wrap = view.getBoundingClientRect();
    // only a card that is not on the screen at all is brought into view; a tall card that is partly seen stays where it
    // is, and the glide to the place inside it (panToFrames) does the moving: no centring
    if (box.bottom < wrap.top || box.top > wrap.bottom || box.right < wrap.left || box.left > wrap.right) {
      this.bringIntoView(canvas, node);
    }
    let first = true;
    let told = false;
    const framesBefore = this.frames.length;
    for (const p of named) {
      const pieces = (p.pieces || []).flatMap((q) => {
        const [tex, pick] = Array.isArray(q) ? q : [q, 1];
        const codes = this.glyphs([renderMath(String(tex), false)]).map((g) => g.code);
        if (!codes.length) return [];
        if (pick !== "all") return [{ tex, codes, pick: Math.max(parseInt(pick, 10) || 1, 1) }];
        return Array.from({ length: PIECES_MAX }, (_, k) => ({ tex, codes, pick: k + 1, optional: k > 0 }));
      });
      for (const [from, to] of rangesOf(p.lines)) {
        const held = this.canvasHelpers.blocksHolding(blocks, from, to);
        for (const piece of pieces.length ? pieces : [null]) {
          const key = file.path + "#" + node.id + ":" + from + "-" + to + (piece ? " " + piece.tex + " " + piece.pick : "");
          if (this.frames.some((f) => f.key === key)) continue;
          const opts = { key, hold: !!params.hold, scroll: first, piece, canvas };
          first = false;
          this.frame(view, () => {
            const sizer = node.contentEl.querySelector(".markdown-preview-sizer");
            const sections = sizer ? this.canvasHelpers.drawnBlocks(sizer) : [];
            const targets = held.flatMap((i) => (sections[i] ? this.inside(sections[i]) : []));
            const rect = this.around(targets);
            if (!told) {
              told = true;
              this.log("canvas card: " + blocks.length + " block(s) in the text, " + sections.length + " drawn, blocks " + held.join(",") + " wanted, " + targets.length + " part(s), rect " + JSON.stringify(rect));
            }
            return rect && { parts: targets };
          }, opts);
        }
      }
    }
    this.log("done: canvas " + file.path + " card " + node.id + ", " + this.frames.length + " frame(s) up");
    await this.panToFrames(canvas, this.frames.slice(framesBefore), node);
  }

  // The canvas shifts, keeping its zoom, by as much as the framed places lack to be on the screen: the move is a glide
  // of the viewport, never a centring. The frames are measured once they have a place (a card draws its formulas a
  // moment late).
  async panToFrames(canvas, handles, node) {
    try {
      let box = null;
      for (let i = 0; i < 20 && !box; i++) {
        const rects = handles.map((h) => h.rect).filter(Boolean);
        if (rects.length) {
          box = {
            top: Math.min(...rects.map((r) => r.top)),
            bottom: Math.max(...rects.map((r) => r.bottom)),
            left: Math.min(...rects.map((r) => r.left)),
            right: Math.max(...rects.map((r) => r.right)),
          };
        } else await new Promise((r) => setTimeout(r, 100));
      }
      if (!box || typeof canvas.setViewport !== "function") return this.log("canvas pan: no frame to move to");
      const wrap = canvas.wrapperEl.getBoundingClientRect();
      const margin = 90;
      const lack = (lo, hi, wLo, wHi) => {
        if (hi - lo > wHi - wLo - 2 * margin) return lo - (wLo + margin); // larger than the view: its beginning
        if (lo < wLo + margin) return lo - (wLo + margin);
        if (hi > wHi - margin) return hi - (wHi - margin);
        return 0;
      };
      const dx = lack(box.left, box.right, wrap.left, wrap.right);
      const dy = lack(box.top, box.bottom, wrap.top, wrap.bottom);
      if (!dx && !dy) return this.log("canvas pan: the places are in view already");
      // screen pixels per canvas unit, read off the card itself: the zoom value of the canvas is not that number
      const cardBox = node.nodeEl.getBoundingClientRect();
      const z = cardBox.width / (node.width || node.getBBox().maxX - node.getBBox().minX) || 1;
      const [x0, y0] = [canvas.tx, canvas.ty];
      const [x1, y1] = [x0 + dx / z, y0 + dy / z];
      if (!Number.isFinite(x1 + y1) || z <= 0) return this.log("canvas pan refused: scale " + z);
      this.log("canvas pan by " + Math.round(dx) + "," + Math.round(dy) + " screen px, scale " + z.toFixed(3) + ", viewport " + Math.round(x0) + "," + Math.round(y0) + " to " + Math.round(x1) + "," + Math.round(y1));
      this.glide(0, 1, (k) => canvas.setViewport(x0 + (x1 - x0) * k, y0 + (y1 - y0) * k, canvas.tZoom));
    } catch (e) {
      this.log("canvas pan failed: " + e);
    }
  }

  // A folded heading or list that hides the lines is unfolded first: there is nothing to look at inside a fold.
  // Both views keep their folds as line ranges, and both take a new list of them.
  unfoldAround(view, from, to) {
    try {
      const mode = view.currentMode;
      const info = mode.getFoldInfo && mode.getFoldInfo();
      if (!info || !Array.isArray(info.folds) || !mode.applyFoldInfo) return 0;
      const sections = view.getMode() === "preview" ? view.previewMode.renderer.sections || [] : null;
      const hides = (f) => {
        let end = f.to;
        if (sections) {
          // reading view names a folded heading by its own line; what it hides runs to the next heading of its
          // level or above
          const i = sections.findIndex((s) => s.start && s.start.line === f.from);
          if (i < 0) return false;
          const next = sections.slice(i + 1).find((s) => s.level <= sections[i].level);
          end = next ? next.start.line - 1 : info.lines;
        }
        return f.from <= to && end >= from;
      };
      const keep = info.folds.filter((f) => !hides(f));
      if (keep.length === info.folds.length) return 0;
      mode.applyFoldInfo({ ...info, folds: keep });
      return info.folds.length - keep.length;
    } catch (e) {
      this.log("unfold failed: " + ((e && e.stack) || e));
      return 0;
    }
  }

  // A collapsed callout («> [!quote]-») over the lines is opened, once: if I close it again it stays closed. Only
  // its look is changed, exactly as a click on its title would; the text of the note is not touched.
  openCallouts(root, done) {
    let n = 0;
    for (const callout of root.querySelectorAll(".callout.is-collapsed")) {
      if (done.has(callout)) continue;
      done.add(callout);
      callout.classList.remove("is-collapsed");
      const fold = callout.querySelector(":scope > .callout-title .callout-fold");
      if (fold) fold.classList.remove("is-collapsed");
      const content = callout.querySelector(":scope > .callout-content");
      if (content) content.style.display = "";
      n += 1;
    }
    if (n) this.log("opened " + n + " collapsed callout(s)");
  }

  // The rows of a table that hold the lines. The first line of a table is its header, the second the dashes under
  // it, then one line per row.
  rowsOf(table, top, from, to) {
    const trs = table.querySelectorAll("tr");
    const rows = new Set();
    for (let line = Math.max(from, top); line <= to; line++) {
      const tr = trs[line - top <= 1 ? 0 : line - top - 1];
      if (tr) rows.add(tr);
    }
    return [...rows];
  }

  // The displayed formula the lines lie in, when they are rows of it and not all of it. A chain written as one
  // environment («aligned», «cases», a matrix) has a row per «\\» of that environment; a «\\» inside braces or inside
  // an inner environment belongs to something smaller and is not counted. Gives the first and last line of the
  // formula, the numbers of the rows the lines stand in, how many rows there are, and how many displayed formulas
  // stand above this one in the note from a given line on (reading view finds the drawn formula by that).
  rowsWanted(view, from, to) {
    const lines = view.getViewData().split("\n");
    // «$$» opens a formula and closes it, except inside a fenced block of code
    const formulas = [];
    let open = -1;
    let fenced = false;
    lines.forEach((line, i) => {
      if (open < 0 && /^[\s>]*(```|~~~)/.test(line)) fenced = !fenced;
      if (fenced) return;
      for (let at = line.indexOf("$$"); at >= 0; at = line.indexOf("$$", at + 2)) {
        if (open < 0) open = i;
        else {
          formulas.push({ top: open, bottom: i });
          open = -1;
        }
      }
    });
    const formula = formulas.find((f) => f.top <= from && f.bottom >= to && f.bottom > f.top);
    if (!formula) return null;
    const token = /\\begin\{[^}]*\}|\\end\{[^}]*\}|\\\\(?:\s*\[[^\]]*\])?|\\\S|[{}]|%.*|\$\$|\S/g;
    const rows = new Set();
    let depth = 0; // environments open
    let braces = 0;
    let row = 0;
    let filled = false; // the row has something in it
    let total = 0;
    for (let i = formula.top; i <= formula.bottom && !total; i++) {
      for (const [t] of lines[i].replace(/^(\s*>)+\s?/, "").matchAll(token)) {
        if (t === "$$" || t[0] === "%") continue;
        if (t.startsWith("\\begin{")) depth += 1;
        else if (t.startsWith("\\end{")) {
          depth -= 1;
          if (depth === 0) {
            total = row + (filled ? 1 : 0);
            break;
          }
        } else if (t === "{") braces += 1;
        else if (t === "}") braces -= 1;
        else if (t.startsWith("\\\\") && depth === 1 && braces === 0) {
          row += 1;
          filled = false;
        } else if (depth >= 1) {
          filled = true;
          if (i >= from && i <= to) rows.add(row);
        }
      }
    }
    if (total < 2 || !rows.size || rows.size === total) return null;
    const above = (line) => formulas.filter((f) => f.top >= line && f.bottom < formula.top).length;
    return { top: formula.top, bottom: formula.bottom, end: lines[formula.bottom].length, rows: [...rows], total, above };
  }

  // The drawn rows of a formula: MathJax lays an environment out as a table. Gives the rows asked for, or null while
  // the formula is not drawn yet, or when it is laid out in another number of rows than its source says.
  drawnRows(formula, wanted) {
    const table = formula && formula.querySelector("mjx-mtable");
    if (!table) return null;
    const rows = [...table.querySelectorAll("mjx-mtr, mjx-mlabeledtr")].filter((r) => r.closest("mjx-mtable") === table);
    return rows.length === wanted.total ? wanted.rows.map((i) => rows[i]) : null;
  }

  // The characters MathJax has drawn under the elements, in reading order. Each is an <mjx-c> whose class names its
  // code point; the invisible ones (function application and the like) are left out.
  glyphs(roots) {
    const out = [];
    for (const root of roots) {
      for (const el of root.matches("mjx-c") ? [root] : root.querySelectorAll("mjx-c")) {
        const m = /(?:^|\s)mjx-c([0-9A-F]+)/.exec(el.getAttribute("class") || "");
        if (m && !/^206[1-4]$/.test(m[1])) out.push({ el, code: m[1] });
      }
    }
    return out;
  }

  // The drawn characters of a piece of a formula among what is drawn in the elements: the first place it stands
  // at, or the second and so on (pick); null if it does not stand there that many times.
  findPiece(parts, codes, pick = 1) {
    const drawn = this.glyphs(parts);
    for (let i = 0; i + codes.length <= drawn.length; i++) {
      if (!codes.every((c, j) => drawn[i + j].code === c)) continue;
      pick -= 1;
      if (!pick) return drawn.slice(i, i + codes.length).map((g) => g.el);
      i += codes.length - 1;
    }
    return null;
  }

  // A frame that a newer one has come to stand on goes: two frames that cross each other show nothing. Frames that
  // only touch, like those around neighbouring pieces of a formula, both stay.
  giveWay(newer) {
    const a = newer.rect;
    for (const f of this.frames.slice()) {
      const b = f.rect;
      if (f === newer || f.n > newer.n || !b) continue;
      const across = Math.min(a.right, b.right) - Math.max(a.left, b.left);
      const down = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
      if (across <= 4 || down <= 4) continue;
      this.frames = this.frames.filter((x) => x !== f);
      f.undo(false);
    }
  }

  // What is magnified in a rendered block is what stands inside it, not the block itself: the editor and the reading
  // view both measure their blocks to lay the page out, and a block that measured larger would shift their count of
  // everything below it.
  inside(block) {
    // the pencil the editor hangs on a rendered block is no part of what the block shows
    const parts = [...block.children].filter(
      (el) => !el.matches(".embed-actions, .edit-block-button") && el.getBoundingClientRect().height > 0
    );
    return parts.length ? parts : [block];
  }

  // The smallest rectangle, in screen coordinates, around everything in the list that is drawn; null if nothing is.
  // Each element is measured as it stands at the given magnification, whatever it has grown to by now: the frame
  // takes its final place at once and does not chase the growing thing.
  around(elements, scale = 1) {
    const rects = [];
    for (const el of elements) {
      if (!el.isConnected) continue;
      const r = el.getBoundingClientRect();
      if (!(r.height > 0)) continue;
      const k = scale / (new DOMMatrixReadOnly(getComputedStyle(el).transform).a || 1);
      const x = (r.left + r.right) / 2;
      const y = (r.top + r.bottom) / 2;
      rects.push({ top: y - (y - r.top) * k, bottom: y + (r.bottom - y) * k, left: x - (x - r.left) * k, right: x + (r.right - x) * k });
    }
    if (!rects.length) return null;
    return {
      top: Math.min(...rects.map((r) => r.top)),
      bottom: Math.max(...rects.map((r) => r.bottom)),
      left: Math.min(...rects.map((r) => r.left)),
      right: Math.max(...rects.map((r) => r.right)),
    };
  }

  // The inside of an element, in screen coordinates: whatever sticks out of a box that cuts or scrolls ends here.
  inner(el) {
    const r = el.getBoundingClientRect();
    const left = r.left + el.clientLeft;
    const top = r.top + el.clientTop;
    return { left, top, right: left + el.clientWidth, bottom: top + el.clientHeight };
  }

  // How much the place is magnified: by ZOOM, or by less where a tall block would grow by more than GROW upwards
  // and downwards, where the margins of the page leave a wide line no room to grow sideways (the frame stands in
  // them too), or where a wall is in the way: a box that cuts off whatever sticks out of it.
  scaleFor(r, page, walls) {
    const width = r.right - r.left;
    const height = r.bottom - r.top;
    const margin = Math.min(r.left - page.left, page.right - r.right) - FRAME_PAD - 2;
    let k = Math.min(ZOOM, (2 * GROW) / height, (2 * margin) / width);
    for (const w of walls) {
      k = Math.min(k, (2 * Math.min(r.left - w.left, w.right - r.right)) / width, (2 * Math.min(r.top - w.top, w.bottom - r.bottom)) / height);
    }
    return 1 + Math.max(0, k);
  }

  // The magnification for the pieces, and the way made free for it. Between a piece and the page there may be boxes
  // that cut off, or scroll, what sticks out of them: a table stands in one. A box that scrolls its content already
  // is a wall, and the piece grows no further than to it. A box that holds its content whole is opened for as long
  // as the lens is up, so that a table row can grow over the edge of its table and no scrollbar appears under it.
  // The opening is an animation as well, and it is checked: if the box did not open, or the page moved by it, it is
  // closed again and counted as a wall.
  lens(parts, plain, scroller) {
    const page = this.inner(scroller);
    const boxes = new Set();
    for (const p of parts) {
      for (let x = p.parentElement; x && x !== scroller; x = x.parentElement) {
        const style = getComputedStyle(x);
        if (style.overflowX !== "visible" || style.overflowY !== "visible") boxes.add(x);
      }
    }
    const walls = [...boxes].filter((x) => x.scrollWidth > x.clientWidth || x.scrollHeight > x.clientHeight);
    const whole = [...boxes].filter((x) => !walls.includes(x));
    let scale = this.scaleFor(plain, page, walls.map((x) => this.inner(x)));
    const grown = this.around(parts, scale);
    const tight = whole.filter((x) => {
      const w = this.inner(x);
      return grown.left < w.left || grown.right > w.right || grown.top < w.top || grown.bottom > w.bottom;
    });
    let opened = tight.map((x) => {
      // a plain block that cuts its content also keeps the margins of that content inside: it goes on doing so
      const open = getComputedStyle(x).display === "block" ? { overflow: "visible", display: "flow-root" } : { overflow: "visible" };
      return x.animate([open, open], { duration: 1, fill: "forwards" });
    });
    const now = this.around(parts);
    const still = now && ["left", "right", "top", "bottom"].every((side) => Math.abs(now[side] - plain[side]) < 0.5);
    if (!still || tight.some((x) => getComputedStyle(x).overflowX !== "visible")) {
      opened.forEach((a) => a.cancel());
      opened = [];
      scale = this.scaleFor(plain, page, [...walls, ...tight].map((x) => this.inner(x)));
    }
    this.log("lens: " + parts.length + " piece(s) magnified " + scale.toFixed(3) + " times" + (opened.length ? ", " + opened.length + " box(es) opened" : ""));
    return { scale, opened };
  }

  // Takes all the frames down. The pieces go back to their size first and are let go of when they have arrived; a
  // new frame does not wait for that, and neither does the plugin when it is switched off.
  clearFrame(atOnce) {
    for (const letGo of this.letting.splice(0)) letGo();
    for (const f of this.frames.splice(0)) {
      try {
        f.undo(atOnce);
      } catch (e) {
        /* the note was closed meanwhile */
      }
    }
  }

  // The editor, source or live preview. Nothing is selected and the cursor stays where I left it: a cursor inside a
  // formula, a callout or an image link turns the rendered thing back into its source.
  showInEditor(view, from, to, opts) {
    const editor = view.editor;
    const cm = editor.cm;
    const a = cm.lineBlockAt(editor.posToOffset({ line: from, ch: 0 }));
    const b = cm.lineBlockAt(editor.posToOffset({ line: to, ch: 0 }));
    const box = cm.scrollDOM.getBoundingClientRect();
    const shown = cm.documentTop + a.top >= box.top + 40 && cm.documentTop + b.bottom <= box.bottom - 40;
    if (opts.scroll && !shown) {
      this.glideScroller(cm.scrollDOM, () => editor.scrollIntoView({ from: { line: from, ch: 0 }, to: { line: to, ch: 0 } }, true));
    }
    const opened = new Set();
    const wanted = this.rowsWanted(view, from, to);
    let told = false;
    this.frame(cm.scrollDOM, () => {
      const first = cm.lineBlockAt(editor.posToOffset({ line: from, ch: 0 }));
      const lastBlock = cm.lineBlockAt(editor.posToOffset({ line: to, ch: 0 }));
      // a callout in live preview is one drawn block: the one that stands over the lines is opened if it is collapsed
      for (const widget of cm.contentDOM.querySelectorAll(".cm-callout")) {
        const at = cm.lineBlockAt(cm.posAtDOM(widget));
        if (at.from <= lastBlock.to && at.to >= first.from) this.openCallouts(widget, opened);
      }
      // a table is one drawn block as well: when the lines lie inside it, the frame goes around their rows only
      for (const widget of cm.contentDOM.querySelectorAll(".cm-table-widget")) {
        const at = cm.lineBlockAt(cm.posAtDOM(widget));
        const top = cm.state.doc.lineAt(at.from).number - 1;
        const table = widget.querySelector("table");
        if (table && top <= from && cm.state.doc.lineAt(at.to).number - 1 >= to) {
          const rows = this.rowsOf(table, top, from, to);
          if (!told) this.log("editor: " + rows.length + " table row(s) framed");
          told = true;
          return { parts: rows };
        }
      }
      // and so is a displayed formula: when the lines are rows of it, the frame goes around those rows
      if (wanted) {
        const a = editor.posToOffset({ line: wanted.top, ch: 0 });
        const b = editor.posToOffset({ line: wanted.bottom, ch: wanted.end });
        for (const formula of cm.contentDOM.querySelectorAll('mjx-container[display="true"]')) {
          let at;
          try {
            at = cm.posAtDOM(formula);
          } catch (e) {
            continue;
          }
          const rows = at >= a && at <= b && this.drawnRows(formula, wanted);
          if (!rows) continue;
          if (!told) this.log("editor: " + rows.length + " of " + wanted.total + " formula row(s) framed");
          told = true;
          return { parts: rows };
        }
      }
      // otherwise what is drawn for the lines: the lines themselves, and what stands inside a rendered formula,
      // picture or callout
      const parts = [];
      for (const child of cm.contentDOM.children) {
        if (child.classList.contains("cm-gap") || !child.offsetHeight) continue;
        let at;
        try {
          at = cm.lineBlockAt(cm.posAtDOM(child));
        } catch (e) {
          continue; // not a piece of the text
        }
        if (at.from > lastBlock.to || at.to < first.from) continue;
        parts.push(...(child.classList.contains("cm-line") ? [child] : this.inside(child)));
      }
      // until the editor has drawn the lines it has just scrolled to, its own layout says where they are
      const content = cm.contentDOM.getBoundingClientRect();
      const rect = { top: cm.documentTop + first.top, bottom: cm.documentTop + lastBlock.bottom, left: content.left, right: content.right };
      return { parts, rect };
    }, opts);
  }

  // Reading view has no lines, only rendered blocks: the frame goes around the blocks that hold the lines.
  showInReading(view, from, to, opts) {
    const preview = view.previewMode;
    const box = preview.renderer.previewEl.getBoundingClientRect();
    const drawnNow = (preview.renderer.sections || []).filter((s) => s.el && s.start && s.end && s.start.line <= to && s.end.line >= from);
    const shown = drawnNow.length > 0 && drawnNow.every((s) => {
      const r = s.el.getBoundingClientRect();
      return s.el.isConnected && r.height > 0 && r.top >= box.top + 40 && r.bottom <= box.bottom - 40;
    });
    const scroll = opts.scroll && !shown;
    if (scroll) this.glideScroller(preview.renderer.previewEl, () => preview.applyScroll(Math.max(from - 2, 0)));
    const opened = new Set();
    const wanted = this.rowsWanted(view, from, to);
    let told = false;
    let tries = 0;
    this.frame(preview.renderer.previewEl, () => {
      // the blocks around the place are rendered a moment after the scroll, and not at all while the window is hidden
      const sections = preview.renderer.sections || [];
      const hit = sections.filter((s) => s.el && s.start && s.end && s.start.line <= to && s.end.line >= from);
      hit.forEach((s) => this.openCallouts(s.el, opened));
      let targets = hit.flatMap((s) => this.inside(s.el));
      // inside a table the frame goes around the rows that hold the lines, not around the whole table
      const one = hit.length === 1 && hit[0];
      const table = one && one.el.classList.contains("el-table") && one.start.line <= from && one.end.line >= to && one.el.querySelector("table");
      if (table) targets = this.rowsOf(table, one.start.line, from, to);
      // and inside a displayed formula around the rows of it that hold the lines
      const drawn = wanted && one && one.el.querySelectorAll('mjx-container[display="true"]')[wanted.above(one.start.line)];
      const rows = drawn && this.drawnRows(drawn, wanted);
      if (rows) targets = rows;
      const rect = this.around(targets);
      tries += 1;
      // The lines may lie deep inside a block (a callout, a long list): the view was scrolled to the lines, and the
      // top of the frame would be above the screen. A block of moderate length is shown from its beginning instead.
      const begins = hit.length ? Math.min(...hit.map((s) => s.start.line)) : from;
      if (scroll && rect && !told && !table && begins < from && to - begins < 25) {
        this.glideScroller(preview.renderer.previewEl, () => preview.applyScroll(Math.max(begins - 2, 0)));
      }
      const kind = table ? " table row(s)" : rows ? " of " + wanted.total + " formula row(s)" : " block(s)";
      if (rect && !told) this.log("reading view: frame around " + targets.length + kind);
      else if (!rect && tries === 12) this.log("reading view: nothing to frame, " + sections.length + " block(s) known");
      told = told || !!rect;
      return rect && { parts: targets };
    }, opts);
  }

  // A frame: one rectangle with lit corners around a place, above the content (styles.css). Several can be up at
  // once, each around its own place. It lives in the
  // element that scrolls, so it moves with the text. Where exactly it stands is asked again and again while it is
  // up: the editor measures the lines it has just scrolled to a moment later, and a formula, a picture or a callout
  // that opens moves everything below it. It is taken down once the window has shown it for FRAME_MS in total, and
  // only the time in which the window really draws frames counts: minimised, or behind a full-screen game, Obsidian
  // draws nothing (and renders no reading view), so a place pointed at meanwhile is still framed when I come back.
  // A held frame (opts.hold) stays instead until the tutor has finished speaking about it, and TAIL_MS longer.
  //
  // The frame is a lens: the drawn pieces it surrounds grow a little while it is up. They grow by an animation and
  // not by a class or a style, because the editor puts the attributes of its lines back the moment they change, and
  // an animation is no attribute. Nothing is left on the note when the frame goes.
  frame(scroller, where, opts = {}) {
    const el = scroller.createDiv({ cls: "tutor-frame" });
    el.style.display = "none";
    if (getComputedStyle(scroller).position === "static") scroller.style.position = "relative";
    const grown = new Map();
    let opened = [];
    let first = null;
    let scale = 0;
    let seen = 0;
    let held = !!opts.hold;
    let until = FRAME_MS;
    let failed = false;
    let drawn = false;
    let missed = 0; // ticks in a row in which the piece of the formula was not found
    const pad = opts.piece ? PIECE_PAD : FRAME_PAD;
    const step = 250;
    // quick: the canvas moved (my glide or my hand), so the frame is put where the place now stands, at once
    const tick = (quick) => {
      if (!quick) {
        requestAnimationFrame(() => (drawn = true));
        if (!drawn) return;
        drawn = false;
      }
      try {
        let found = where();
        if (opts.piece && found && found.parts && found.parts.length) {
          // The piece of the formula inside what is drawn for the lines. The editor draws a formula a moment after
          // its source, so nothing is framed until the piece is there; if it never comes, the lines are framed.
          const hit = this.findPiece(found.parts.filter((p) => p.isConnected), opts.piece.codes, opts.piece.pick);
          missed = hit ? 0 : missed + 1;
          if (missed === 8 && !opts.piece.optional) this.log("piece not found on the lines: " + opts.piece.tex + " (" + opts.piece.pick + ")");
          if (hit) found = { parts: hit };
          else if (missed < 8 || opts.piece.optional) found = null;
        }
        const parts = found && found.parts ? found.parts.filter((p) => p.isConnected) : [];
        // a piece that is no longer pointed at is let go of: the editor shows the source of a formula first and
        // draws the formula in its place a moment later
        for (const [p, grow] of grown) {
          if (p.isConnected && parts.includes(p)) continue;
          grow.cancel();
          grown.delete(p);
        }
        const plain = this.around(parts);
        let r = (found && found.rect) || null;
        if (plain) {
          // the lens is set up for the pieces it finds first, and anew when others have taken their place
          if (!scale || !parts.includes(first)) {
            opened.forEach((a) => a.cancel());
            ({ scale, opened } = this.lens(parts, plain, scroller));
            first = parts[0];
          }
          for (const p of parts) {
            if (scale === 1 || grown.has(p)) continue;
            const grow = [{ transform: "none" }, { transform: "scale(" + scale + ")" }];
            grown.set(p, p.animate(grow, { duration: 300, easing: "cubic-bezier(0.2, 0.9, 0.2, 1)", fill: "forwards" }));
          }
          r = this.around(parts, scale);
        }
        if (r) {
          const s = scroller.getBoundingClientRect();
          el.style.top = r.top - s.top + scroller.scrollTop - pad + "px";
          el.style.left = r.left - s.left + scroller.scrollLeft - pad + "px";
          el.style.width = r.right - r.left + 2 * pad + "px";
          el.style.height = r.bottom - r.top + 2 * pad + "px";
          // around a small thing the corners are small, or they would close into a full border
          const small = Math.min(r.right - r.left, r.bottom - r.top) + 2 * pad;
          el.style.setProperty("--corner", Math.max(5, Math.min(20, Math.round(small * 0.3))) + "px");
          el.style.setProperty("--line", (small < 40 ? 2 : 3) + "px");
        }
        el.style.display = r ? "" : "none";
        handle.rect = r && { top: r.top - pad, bottom: r.bottom + pad, left: r.left - pad, right: r.right + pad };
        if (handle.rect) this.giveWay(handle);
      } catch (e) {
        if (!failed) this.log("frame failed: " + ((e && e.stack) || e));
        failed = true;
      }
      if (quick) return;
      seen += step;
      if (seen < (held ? HOLD_MAX_MS : until)) return;
      this.frames = this.frames.filter((f) => f !== handle);
      handle.undo(false);
    };
    const timer = setInterval(tick, step);
    // On a canvas the content moves under the frame (a transform, no scrollTop): while the viewport changes, the frame
    // is put again on every drawn frame of the screen.
    let followFrame = 0;
    let followSig = "";
    const follow = () => {
      const c = opts.canvas;
      const sig = c.tx + "," + c.ty + "," + c.tZoom;
      if (sig !== followSig) {
        followSig = sig;
        tick(true);
      }
      followFrame = requestAnimationFrame(follow);
    };
    if (opts.canvas) followFrame = requestAnimationFrame(follow);
    const undo = (atOnce) => {
      clearInterval(timer);
      cancelAnimationFrame(followFrame);
      el.remove();
      this.log("frame taken down after " + seen / 1000 + " s on screen");
      const drop = () => [...grown.values(), ...opened].forEach((a) => a.cancel());
      if (atOnce) return drop();
      for (const grow of grown.values()) {
        try {
          grow.reverse();
        } catch (e) {
          grow.cancel();
        }
      }
      // a box stays open until the piece that stuck out of it is back inside
      const letGo = () => {
        clearTimeout(late);
        this.letting = this.letting.filter((f) => f !== letGo);
        drop();
      };
      const late = setTimeout(letGo, 350);
      this.letting.push(letGo);
    };
    this.count = (this.count || 0) + 1;
    const handle = {
      key: opts.key,
      n: this.count, // frames are numbered in the order they were put up
      rect: null, // where the frame stands on the screen, padding included
      optional: !!opts.piece?.optional,
      undo,
      hold: () => (held = true),
      release: () => {
        if (held) until = seen + TAIL_MS;
        held = false;
      },
    };
    this.frames.push(handle);
    tick();
    setTimeout(tick, 50); // by now a frame has been drawn if the window is on screen: the frame appears at once
  }

  reportWindow() {
    const file = this.app.workspace.getActiveFile();
    fs.mkdirSync(STATE_DIR, { recursive: true });
    fs.writeFileSync(this.windowFile, JSON.stringify({app:'Obsidian', projects:[this.app.vault.adapter.getBasePath()], file:file ? this.app.vault.adapter.getFullPath(file.path) : null, version:this.manifest.version}));
  }

  report(pointedView = null) {
    this.reportWindow();
    const view = pointedView || this.app.workspace.activeLeaf?.view;
    if (!view || !view.file) return;
    const editor = view.editor;
    const pdf = this.pdfSelection(view, view.containerEl?.ownerDocument?.getSelection?.());
    const state = {
      path: this.app.vault.adapter.getFullPath(view.file.path),
      line: editor ? editor.getCursor("head").line + 1 : 1,
      selection: editor?.somethingSelected()
        ? [editor.getCursor("from").line + 1, editor.getCursor("to").line + 1]
        : null,
      selected: editor?.somethingSelected() ? editor.getSelection().slice(0, 2000) : null,
      updated: new Date().toISOString(),
      pointer: this.pointerHelpers.freshPointer(this.pointer, this.app.vault.adapter.getFullPath(view.file.path)),
      lasso_queue: this.lassoQueue || [],
      pdf,
    };
    fs.mkdirSync(STATE_DIR, { recursive: true });
    fs.writeFileSync(STATE_FILE, JSON.stringify(state));
  }
};
