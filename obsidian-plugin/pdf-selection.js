// Text selected in Obsidian's PDF viewer (pdf.js text layer): the page and the text. Local only.
function pdfSelection(view, selection) {
  if (!view || view.getViewType?.() !== 'pdf' || !selection || selection.isCollapsed || !selection.rangeCount) return null;
  const text = String(selection.toString()).replace(/\s+/g, ' ').trim();
  if (!text) return null;
  const range = selection.getRangeAt(0);
  const node = range.startContainer.nodeType === 1 ? range.startContainer : range.startContainer.parentElement;
  if (!node || !view.containerEl?.contains(node)) return null;
  const page = Number(node.closest?.('.page')?.getAttribute('data-page-number'));
  return { page: Number.isInteger(page) && page > 0 ? page : null, text: text.slice(0, 2000) };
}
// The pixels of the page canvas under a screen region, grown by a margin and kept inside the canvas.
function cropBox(page, canvas, region, margin) {
  if (!page.width || !page.height) return null;
  const kx = canvas.width / page.width, ky = canvas.height / page.height;
  const x0 = Math.max(0, Math.floor((region.left - page.left - margin) * kx));
  const y0 = Math.max(0, Math.floor((region.top - page.top - margin) * ky));
  const x1 = Math.min(canvas.width, Math.ceil((region.right - page.left + margin) * kx));
  const y1 = Math.min(canvas.height, Math.ceil((region.bottom - page.top + margin) * ky));
  return x1 > x0 && y1 > y0 ? { sx: x0, sy: y0, sw: x1 - x0, sh: y1 - y0 } : null;
}
// The bounding box of a lasso loop, screen pixels.
function lassoBox(points) {
  if (!points || !points.length) return null;
  const xs = points.map((p) => p.x), ys = points.map((p) => p.y);
  return { left: Math.min(...xs), top: Math.min(...ys), right: Math.max(...xs), bottom: Math.max(...ys) };
}
// The lasso box grown over the words it touches, and over those that touch those, for at most `rounds` rounds: the
// box of the circled area and the box of the text come together, and an object is taken whole.
function growToWords(box, words, rounds) {
  let grown = { left: box.left, top: box.top, right: box.right, bottom: box.bottom };
  for (let i = 0; i < rounds; i++) {
    const touched = words.filter((w) => w.left <= grown.right && w.right >= grown.left && w.top <= grown.bottom && w.bottom >= grown.top);
    const next = {
      left: Math.min(grown.left, ...touched.map((w) => w.left)), top: Math.min(grown.top, ...touched.map((w) => w.top)),
      right: Math.max(grown.right, ...touched.map((w) => w.right)), bottom: Math.max(grown.bottom, ...touched.map((w) => w.bottom)),
    };
    if (next.left === grown.left && next.top === grown.top && next.right === grown.right && next.bottom === grown.bottom) break;
    grown = next;
  }
  return grown;
}
// A box widened around its centre to at least `width` x `height`: a circled "=" alone is too little for the recognizer,
// it needs the symbols next to it.
function padToMinimum(box, width, height) {
  const w = Math.max(0, (width - (box.right - box.left)) / 2), h = Math.max(0, (height - (box.bottom - box.top)) / 2);
  return { left: box.left - w, top: box.top - h, right: box.right + w, bottom: box.bottom + h };
}
// The page element (with its number) that holds the centre of a box: where an area without a text layer belongs.
function pageUnder(container, box) {
  if (!container || !box) return null;
  const cx = (box.left + box.right) / 2, cy = (box.top + box.bottom) / 2;
  return [...container.querySelectorAll('.page')].find((el) => {
    const r = el.getBoundingClientRect();
    return cx >= r.left && cx <= r.right && cy >= r.top && cy <= r.bottom;
  }) || null;
}
// What a lasso over a PDF reports: the words it caught, else a note that the area has no text layer (an "=", a figure).
function lassoText(words, hasImage) {
  const text = words.join(' ');
  return text || (hasImage ? '(an area without a text layer; see the image)' : '');
}
// Is a PDF open anywhere in the workspace, also in a tab behind the others: the formula recognizer lives while it is.
function pdfOpen(workspace) {
  return workspace.getLeavesOfType('pdf').length > 0;
}
module.exports = { pdfSelection, cropBox, pdfOpen, lassoBox, pageUnder, lassoText, growToWords, padToMinimum };
