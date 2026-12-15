const { test } = require('node:test');
const assert = require('node:assert/strict');
const { pdfSelection } = require('./pdf-selection');
const view = (inside = true) => ({ getViewType: () => 'pdf', containerEl: { contains: () => inside } });
const selection = (text, page, collapsed = false) => ({
  isCollapsed: collapsed, rangeCount: 1, toString: () => text,
  getRangeAt: () => ({ startContainer: { nodeType: 1, closest: () => ({ getAttribute: () => page }) } }),
});
test('names the page and the text of a selection in a PDF view', () => {
  assert.deepEqual(pdfSelection(view(), selection('  x_t \n  = alpha ', '7')), { page: 7, text: 'x_t = alpha' });
});
test('ignores an empty selection, a selection outside the PDF view and other views', () => {
  assert.equal(pdfSelection(view(), selection('x', '1', true)), null);
  assert.equal(pdfSelection(view(false), selection('x', '1')), null);
  assert.equal(pdfSelection({ getViewType: () => 'markdown' }, selection('x', '1')), null);
  assert.equal(pdfSelection(view(), selection('   ', '1')), null);
});
const { cropBox } = require('./pdf-selection');
test('maps a screen region onto the pixels of the page canvas', () => {
  // the page is shown 500x700 px at (100,50); its canvas has 1000x1400 pixels: two pixels per screen pixel
  const page = { left: 100, top: 50, width: 500, height: 700 };
  assert.deepEqual(cropBox(page, { width: 1000, height: 1400 }, { left: 150, top: 100, right: 250, bottom: 130 }, 0),
    { sx: 100, sy: 100, sw: 200, sh: 60 });
});
test('adds a margin and stays inside the canvas', () => {
  const page = { left: 0, top: 0, width: 100, height: 100 };
  assert.deepEqual(cropBox(page, { width: 100, height: 100 }, { left: 2, top: 2, right: 98, bottom: 98 }, 5),
    { sx: 0, sy: 0, sw: 100, sh: 100 });
});
test('gives nothing for a region outside the page', () => {
  const page = { left: 0, top: 0, width: 100, height: 100 };
  assert.equal(cropBox(page, { width: 100, height: 100 }, { left: 200, top: 200, right: 300, bottom: 300 }, 0), null);
});
const { pdfOpen } = require('./pdf-selection');
test('a PDF is open when any leaf of the workspace shows one, in the background too', () => {
  assert.equal(pdfOpen({ getLeavesOfType: t => (t === 'pdf' ? [{}] : []) }), true);
  assert.equal(pdfOpen({ getLeavesOfType: () => [] }), false);
});
const { lassoBox, pageUnder, lassoText } = require('./pdf-selection');
test('the box of a lasso loop and the page that holds its centre', () => {
  const box = lassoBox([{ x: 10, y: 20 }, { x: 50, y: 25 }, { x: 30, y: 60 }]);
  assert.deepEqual(box, { left: 10, top: 20, right: 50, bottom: 60 });
  const page = (n, left) => ({ n, getBoundingClientRect: () => ({ left, top: 0, right: left + 100, bottom: 200 }) });
  const pages = [page(1, 0), page(2, 20)];
  const container = { querySelectorAll: () => pages };
  assert.equal(pageUnder(container, box).n, 1);
  assert.equal(pageUnder(container, { left: 500, top: 0, right: 510, bottom: 5 }), null);
  assert.equal(lassoBox([]), null);
});
test('a lasso over an area without a text layer says so and keeps the image', () => {
  assert.equal(lassoText(['x_t', '='], true), 'x_t =');
  assert.match(lassoText([], true), /without a text layer/);
  assert.equal(lassoText([], false), '');
});
const { growToWords } = require('./pdf-selection');
const rect = (left, top, right, bottom) => ({ left, top, right, bottom });
test('the lasso box grows over every word it touches, until it touches no more', () => {
  const lasso = rect(40, 0, 60, 10);
  const words = [rect(0, 0, 45, 10), rect(55, 0, 100, 10), rect(95, 0, 130, 10), rect(0, 40, 130, 50)];
  // the first two words are touched by the loop; the third touches the second, so it comes along; the next line does not
  assert.deepEqual(growToWords(lasso, words, 10), rect(0, 0, 130, 10));
});
test('a word the box only passes near is left out, and growth stops after the given rounds', () => {
  const lasso = rect(40, 0, 60, 10);
  assert.deepEqual(growToWords(lasso, [rect(70, 0, 90, 10)], 10), lasso);
  const chain = [rect(55, 0, 80, 10), rect(75, 0, 100, 10), rect(95, 0, 120, 10)];
  assert.deepEqual(growToWords(lasso, chain, 1), rect(40, 0, 80, 10));
});
const { padToMinimum } = require('./pdf-selection');
test('a tiny box is widened around its centre to the minimum size, a big one is left alone', () => {
  assert.deepEqual(padToMinimum(rect(100, 50, 110, 60), 60, 30), rect(75, 40, 135, 70));
  assert.deepEqual(padToMinimum(rect(0, 0, 200, 100), 60, 30), rect(0, 0, 200, 100));
  assert.deepEqual(padToMinimum(rect(0, 0, 200, 10), 60, 30), rect(0, -10, 200, 20), 'only the short side grows');
});
