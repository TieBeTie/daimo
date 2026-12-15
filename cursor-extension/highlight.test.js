const {test}=require('node:test');
const assert=require('node:assert/strict');
const {lineRanges,tokenRanges}=require('./highlight');
test('highlights exact time height width identifiers together',()=>{
  assert.deepEqual(tokenRanges('time, height, width = tables',['time','height','width']),[[0,4],[6,12],[14,19]]);
  assert.deepEqual(tokenRanges('width + bandwidth',['width']),[[0,5]]);
});
test('highlights both Q and K lines and separate lines without exceeding the document',()=>{
  assert.deepEqual(lineRanges('54-55,60',100),[[54,55],[60,60]]);
  assert.deepEqual(lineRanges('54:7',100),[[54,54]]);
  assert.deepEqual(lineRanges('0,99-120,bad',100),[[99,100]]);
});
