const { test } = require('node:test');
const assert = require('node:assert/strict');
const { compactTabs } = require('./tabs');
test('retains each tab title, URL, window and active state without page contents', () => {
  assert.deepEqual(compactTabs([{id:1,windowId:3,title:'A',url:'https://a.test/',active:true,discarded:false}, {id:2,windowId:4,title:'B',url:'https://b.test/',active:false}]), [
    {id:1,window:3,title:'A',url:'https://a.test/',active:true}, {id:2,window:4,title:'B',url:'https://b.test/',active:false}
  ]);
});
