const test = require('node:test');
const assert = require('node:assert/strict');
const {readWebDocument} = require('./web.js');

test('fetch reads only the relevant visible rendered block and bounds its size', () => {
  const page = {
    title: 'Documentation',
    querySelectorAll: () => [{innerText: 'First section\nRest of page'}],
    body: {innerText: 'Fallback'}
  };
  const result = readWebDocument({kind:'web_fetch', pageChars:13}, page, new URL('https://example.org/docs'));
  assert.equal(result.content, 'First section');
  assert.equal(result.truncated, true);
  assert.equal(result.url, 'https://example.org/docs');
});

test('browser search deduplicates results and keeps snippets short', () => {
  const heading = (title, href, snippet) => ({
    textContent: title,
    closest: (selector) => selector === 'a[href]' ? {href} : {querySelector: () => ({innerText:snippet})}
  });
  const page = {querySelectorAll: () => [
    heading('Rust', 'https://www.google.com/url?q=https%3A%2F%2Fexample.org%2Frust', 'first result'),
    heading('Duplicate', 'https://example.org/rust', 'duplicate'),
    heading('Other', 'https://example.net', 'second')
  ]};
  const result = readWebDocument({kind:'web_search', results:2, snippetChars:5}, page, new URL('https://www.google.com/search?q=rust'));
  assert.deepEqual(result.results.map(({title,snippet})=>[title,snippet]), [['Rust','first'],['Other','secon']]);
});
