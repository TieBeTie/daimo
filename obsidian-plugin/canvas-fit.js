// Fit rendered formulas in local Canvas coordinates, independent of canvas pan/zoom.
function fitMath(math, cell, padding) {
  if (!cell.clientWidth || !cell.offsetWidth) return;
  const canvasScale = cell.getBoundingClientRect().width / cell.offsetWidth;
  const available = cell.clientWidth - padding;
  if (!(canvasScale > 0 && available > 0)) return;
  math.style.setProperty('zoom', '1');
  const content = math.querySelector('svg, mjx-math');
  const natural = content ? content.getBoundingClientRect().width / canvasScale : math.scrollWidth;
  if (!(natural > 0)) return;
  math.style.setProperty('zoom', String(Math.min(1, available / natural)));
}

function fitCard(node) {
  if (node.canvas?.readonly || node.nodeEl?.classList.contains('is-editing') ||
      !node.contentEl?.isConnected || !node.contentEl.querySelector('.wan-scene-style') ||
      typeof node.onResizeDblclick !== 'function') return;
  // Reuse Obsidian's own bottom-edge content fit, including its save and render logic.
  node.onResizeDblclick({preventDefault() {}}, 'bottom');
}

function installCanvasFit(plugin) {
  let frame = null, stopped = false;
  const roots = new Set(), resized = new WeakMap(), changed = new Set();
  const schedule = () => {
    if (stopped || frame !== null) return;
    frame = requestAnimationFrame(scan);
  };
  const resize = new ResizeObserver(entries => {
    for (const entry of entries) {
      const size = `${entry.contentRect.width}:${entry.contentRect.height}`;
      if (resized.get(entry.target) !== size) {
        resized.set(entry.target, size);
        schedule();
      }
    }
  });
  function scan() {
    frame = null;
    if (stopped) return;
    for (const root of roots) {
      if (!root.isConnected) { resize.unobserve(root); roots.delete(root); }
    }
    for (const root of document.querySelectorAll('.canvas-node-content:has(.wan-scene-style)')) {
      if (!roots.has(root)) { roots.add(root); resize.observe(root); }
      const sizer = root.querySelector('.markdown-preview-sizer');
      if (sizer && !roots.has(sizer)) { roots.add(sizer); resize.observe(sizer); }
      for (const table of root.querySelectorAll('table')) {
        for (const cell of table.querySelectorAll('td, th')) {
          const style = getComputedStyle(cell);
          const padding = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight);
          for (const math of cell.querySelectorAll('mjx-container')) {
            changed.add(math);
            fitMath(math, cell, padding + 2);
          }
        }
      }
    }
    for (const leaf of plugin.app.workspace.getLeavesOfType('canvas')) {
      for (const node of leaf.view.canvas?.nodes?.values() || []) fitCard(node);
    }
  }
  const mutation = new MutationObserver(events => {
    if (events.some(event => event.target.parentElement?.closest('.canvas-node-content') ||
        [...event.addedNodes].some(node => node.nodeType === 1 &&
          (node.matches('.canvas-node-content, .wan-scene-style') || node.querySelector('.wan-scene-style'))))) schedule();
  });
  mutation.observe(document.body, {subtree: true, childList: true, characterData: true});
  plugin.registerEvent(plugin.app.workspace.on('layout-change', schedule));
  document.fonts?.ready.then(schedule);
  plugin.register(() => {
    stopped = true;
    if (frame !== null) cancelAnimationFrame(frame);
    mutation.disconnect(); resize.disconnect();
    for (const math of changed) math.style.removeProperty('zoom');
    roots.clear(); changed.clear();
  });
  schedule();
}
module.exports = {fitMath, fitCard, installCanvasFit};
