const {test} = require('node:test');
const assert = require('node:assert/strict');
const {blocksOf, blocksHolding, drawnBlocks} = require('./canvas-goto');

const card = [
  '<span class="x"></span>', // 0
  '# Goal', // 1
  '', // 2
  'First paragraph', // 3
  'goes on', // 4
  '', // 5
  '$$', // 6
  'a=b', // 7
  '', // 8
  'c=d', // 9
  '$$', // 10
  '', // 11
  '| a | b |', // 12
  '| - | - |', // 13
  '| 1 | 2 |', // 14
  '```py', // 15
  'x = 1', // 16
  '', // 17
  'y = 2', // 18
  '```', // 19
].join('\n');

test('a card text is cut into the blocks the reading view draws, with their lines', () => {
  assert.deepEqual(blocksOf(card), [
    {start: 0, end: 0}, {start: 1, end: 1}, {start: 3, end: 4}, {start: 6, end: 10}, {start: 12, end: 14}, {start: 15, end: 19},
  ]);
});

const el = (classes, children = []) => ({ classList: { contains: (c) => classes.includes(c) }, children });

test('drawn blocks are the children of the sizer, with section wrappers opened and the pusher left out', () => {
  const p = el(['el-p']), h = el(['el-h1']), t = el(['el-table']);
  const sizer = { children: [el(['markdown-preview-pusher']), p, el(['markdown-preview-section'], [h, t])] };
  assert.deepEqual(drawnBlocks(sizer), [p, h, t]);
});

test('the blocks that hold given lines are found by their order', () => {
  const blocks = blocksOf(card);
  assert.deepEqual(blocksHolding(blocks, 3, 3), [2]);
  assert.deepEqual(blocksHolding(blocks, 4, 8), [2, 3]);
  assert.deepEqual(blocksHolding(blocks, 100, 101), []);
});
