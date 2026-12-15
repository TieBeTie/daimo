// the window of Cursor as Daimo sees it, with the version of the extension running in it (core plugin_update.rs)
function context(projects, file, version) { return {app:'Cursor', projects, file, version}; }
module.exports = {context};
