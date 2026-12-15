// Daimo copies a new version of the plugin into its folder and names that version in a file of its state
// (core plugin_update.rs). It is due when the file names a version other than the one running: after the reload the
// running one is that version, so the same file asks nothing more.
function due(text, mine) {
  try {
    const version = JSON.parse(text).version;
    return typeof version === "string" && version !== mine;
  } catch (e) {
    return false; // half written or gone: the next change of the file asks again
  }
}
module.exports = { due };
