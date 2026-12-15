function compactTabs(tabs) {
  return tabs.map(t => ({ id: t.id, window: t.windowId, title: t.title || '', url: t.url || '', active: !!t.active }));
}
if (typeof module !== 'undefined') module.exports = { compactTabs };
