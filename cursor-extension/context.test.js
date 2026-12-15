const { test } = require('node:test');
const assert = require('node:assert/strict');
const { context } = require('./context');
test('reports workspace folders and active file without document contents', () => {
  assert.deepEqual(context(['/work/a', '/work/b'], '/work/a/main.rs', '0.0.2'), {app:'Cursor', projects:['/work/a','/work/b'], file:'/work/a/main.rs', version:'0.0.2'});
  assert.deepEqual(context([], null, '0.0.2'), {app:'Cursor', projects:[], file:null, version:'0.0.2'});
});
