const {test} = require('node:test');
const assert = require('node:assert/strict');
const {fitMath, fitCard} = require('./canvas-fit');

test('a wide formula fits its cell at any canvas zoom and grows back on resize', () => {
  let width = 320, canvasZoom = 0.4;
  const styles = new Map();
  const math = {
    style: {setProperty: (k,v) => styles.set(k,v)},
    querySelector: () => ({getBoundingClientRect: () => ({width: 600 * canvasZoom})}),
  };
  const cell = {clientWidth: width, offsetWidth: width, getBoundingClientRect: () => ({width: width * canvasZoom})};
  fitMath(math, cell, 20);
  assert.equal(Number(styles.get('zoom')), 0.5);
  width = 820; cell.clientWidth = cell.offsetWidth = width;
  canvasZoom = 0.7;
  fitMath(math, cell, 20);
  assert.equal(Number(styles.get('zoom')), 1);
});

test('a hidden cell waits until it has a width', () => {
  const math = {style: {setProperty() {throw new Error('hidden math should not change');}}};
  fitMath(math, {clientWidth: 0, offsetWidth: 0}, 20);
});

test('CHTML content fits even when its outer container reports only the cell width', () => {
  const styles = new Map();
  const math = {
    style: {setProperty: (k, v) => styles.set(k, v)},
    scrollWidth: 320,
    querySelector: selector => selector.includes('mjx-math')
      ? {getBoundingClientRect: () => ({width: 600 * 0.4})} : null,
  };
  const cell = {clientWidth: 320, offsetWidth: 320,
    getBoundingClientRect: () => ({width: 320 * 0.4})};
  fitMath(math, cell, 20);
  assert.equal(Number(styles.get('zoom')), 0.5);
});

test('research cards use native height fitting without changing their width or position', () => {
  const calls = [];
  const node = {x: -1920, y: -180, width: 1780, height: 3400, canvas: {readonly: false},
    nodeEl: {classList: {contains: () => false}},
    contentEl: {isConnected: true, querySelector: () => ({})},
    onResizeDblclick(event, side) { event.preventDefault(); calls.push(side); },
  };
  fitCard(node);
  assert.deepEqual(calls, ['bottom']);
  assert.deepEqual([node.x, node.y, node.width], [-1920, -180, 1780]);
  node.canvas.readonly = true;
  fitCard(node);
  node.canvas.readonly = false;
  node.nodeEl.classList.contains = () => true;
  fitCard(node);
  node.nodeEl.classList.contains = () => false;
  node.contentEl.querySelector = () => null;
  fitCard(node);
  assert.deepEqual(calls, ['bottom'], 'leave locked, editing and unrelated cards alone');
});
