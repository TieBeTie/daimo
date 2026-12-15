const { test } = require('node:test');
const assert = require('node:assert/strict');
const { pointedText, freshPointer, insideLasso, closedLoop, pointingView } = require('./pointer');
test('finds the canvas containing the pointer without accepting unrelated panes', () => {
  const target = {};
  const canvas = { file: { path: 'research.canvas' }, containerEl: { contains: x => x === target } };
  const workspace = { getLeavesOfType: kind => kind === 'canvas' ? [{ view: canvas }] : [] };
  assert.equal(pointingView(workspace, target), canvas);
  assert.equal(pointingView(workspace, {}), undefined);
});
test('lasso events keep their path and order, bounded for the voice context', () => {
  const { enqueueLasso } = require('./pointer');
  let q = [];
  for (let i = 0; i < 12; i++) q = enqueueLasso(q, {path:'note.md', text:String(i), updated:i});
  assert.equal(q.length, 10);
  assert.deepEqual(q.map(e => e.text), ['2','3','4','5','6','7','8','9','10','11']);
  assert.equal(q[0].path, 'note.md');
});
test('recognises a freehand circle but not a straight or open movement', () => {
  const circle=Array.from({length:33},(_,i)=>({x:100+60*Math.cos(i*Math.PI/16),y:100+60*Math.sin(i*Math.PI/16)}));
  assert.ok(closedLoop(circle));
  assert.equal(closedLoop(circle.slice(0,17)), null);
  assert.equal(closedLoop(Array.from({length:33},(_,i)=>({x:i*10,y:50}))), null);
});
test('recognises a small loop around a single formula symbol', () => {
  const circle=Array.from({length:25},(_,i)=>({x:100+12*Math.cos(i*Math.PI/12),y:100+12*Math.sin(i*Math.PI/12)}));
  assert.ok(closedLoop(circle));
});
test('a lasso includes content in its polygon and excludes neighbouring content', () => {
  const loop = [{x:0,y:0},{x:100,y:0},{x:100,y:100},{x:0,y:100}];
  assert.equal(insideLasso({x:50,y:50}, loop), true);
  assert.equal(insideLasso({x:120,y:50}, loop), false);
  assert.equal(insideLasso({x:50,y:50}, []), false);
});
test('points at the word under the cursor, including Q and K', () => {
  assert.equal(pointedText('RoPE rotates Q and K.', 13), 'Q');
  assert.equal(pointedText('RoPE rotates Q and K.', 19), 'K');
  assert.equal(pointedText('   ', 1), '');
});
test('context expires and never follows the pointer into another file', () => {
  const p = { path: 'note.md', text: 'Q', updated: 1000 };
  assert.equal(freshPointer(p, 'note.md', 2000).text, 'Q');
  assert.equal(freshPointer(p, 'other.md', 2000), null);
  assert.equal(freshPointer(p, 'note.md', 17000), null);
});
