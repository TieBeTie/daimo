let previous = null;
function report(force = false) {
  const text = String(window.getSelection() || '');
  if (force || text !== previous) {
    previous = text;
    chrome.runtime.sendMessage({ type: 'selection', text }).catch(() => {});
  }
}
document.addEventListener('selectionchange', () => report());
setInterval(() => report(true), 20000);
report();
