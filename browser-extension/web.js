/* Chrome serializes this function when injecting it into the page. */
function readWebDocument(request, page = document, address = location) {
  const url = new URL(address.href);
  if (request.loadedUrl && url.href !== request.loadedUrl)
    return {error: 'The browser tab changed before the page could be read.'};
  const bounded = (text, limit) => {
    const prefix = text.slice(0, limit);
    return prefix.replace(/[\uD800-\uDBFF]$/, '');
  };
  const publicHttp = link => /^https?:$/.test(link.protocol) &&
    !link.username && !link.password && link.hostname.includes('.') &&
    /[a-z]/i.test(link.hostname) && !/\.(?:local|localhost)\.?$/i.test(link.hostname);
  if (!publicHttp(url)) return {error: 'The browser did not reach a public page.'};
  if (request.kind === 'web_search') {
    if (url.origin !== 'https://www.google.com' || url.pathname !== '/search')
      return {error: 'The search results did not load. Check the search tab and try again.'};
    const results = [];
    const seen = new Set();
    for (const heading of page.querySelectorAll('h3')) {
      const anchor = heading.closest('a[href]');
      if (!anchor) continue;
      let link;
      try {
        link = new URL(anchor.href, url);
        if (link.origin === url.origin && link.pathname === '/url')
          link = new URL(link.searchParams.get('q') || link.searchParams.get('url') || '');
      } catch (_) { continue; }
      if (!publicHttp(link) || link.origin === url.origin || seen.has(link.href)) continue;
      const title = bounded((heading.textContent || '').trim(), 300);
      if (!title) continue;
      const block = heading.closest('.MjjYud, .g, [data-snhf]');
      const snippet = block?.querySelector('.VwiC3b, [data-sncf]')?.innerText || '';
      seen.add(link.href);
      results.push({title, url: link.href, snippet: bounded(snippet.trim(), request.snippetChars)});
      if (results.length >= request.results) break;
    }
    if (!results.length && !page.querySelector('#search'))
      return {error: 'The search page is not ready. Check the browser tab and try again.'};
    return {results};
  }
  let text = '';
  for (const root of page.querySelectorAll('main, article, [role="main"]')) {
    const candidate = (root.innerText || '').trim();
    if (candidate.length > text.length) text = candidate;
  }
  if (!text) text = (page.body?.innerText || '').trim();
  if (!text) return {url: url.href, content: '', truncated: false};
  return {url: url.href, title: bounded(page.title || '', 300),
    content: bounded(text, request.pageChars), truncated: text.length > request.pageChars};
}

let webTab;
async function runWebCommand(api, request) {
  const target = request.target;
  let tabId;
  let event;
  if (webTab && !request.observe) {
    const tab = await api.tabs.get(webTab.id).catch(() => null);
    if (tab?.url === webTab.url && !tab.pendingUrl) {
      tabId = tab.id;
      if (tab.url === target && tab.status === 'complete' && request.deadline > Date.now()) {
        event = {id: request.requestId, source:'browser', status:'ready', kind:request.kind,
          target, tabId, loadedUrl: tab.url};
      }
    }
  }
  if (!event) {
    event = await new Promise(resolve => {
      openCommand(api, {...request, target, tabId, previousUrl: webTab?.url, active: false}, resolve);
    });
  }
  if (event.status !== 'ready') return event;
  try {
    webTab = {id: event.tabId, url: event.loadedUrl};
    const [injection] = await api.scripting.executeScript({
      target: {tabId: event.tabId}, func: readWebDocument, args: [{...request, loadedUrl: event.loadedUrl}],
    });
    if (injection?.result?.error) return {...event, status: 'error', reason: injection.result.error};
    if (!injection?.result) return {...event, status: 'error', reason: 'Could not read the browser page.'};
    return {...event, data: injection.result};
  } catch (_) {
    return {...event, status: 'error', reason: 'Could not read the browser page.'};
  }
}

if (typeof module !== 'undefined') module.exports = {readWebDocument};
