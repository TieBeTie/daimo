// The receiver of the testers' journals: a Google Apps Script web app in the author's account. The tutor posts
// {code, name, text} once per finished day (core/crates/app/src/upload.rs); the file goes into a private folder of
// the author's Drive, one subfolder per invitation code. Nothing can be read through this address.
//
// Script properties (Project settings, Script properties):
//   CODES      the invitation codes, comma-separated, e.g. "anna-7f3k,timur-q9x2"
//   FOLDER_ID  the id of the Drive folder that receives the journals (from its address: .../folders/<id>)

var MAX_BYTES = 5 * 1024 * 1024; // a day of journal is kilobytes; anything larger is refused
// a day of the journal, the report of the computer sent once at the first start, or a spoken feedback
var NAME = /^(\d{4}-\d{2}-\d{2}\.jsonl|machine-\d{4}-\d{2}-\d{2}\.json|feedback-\d{4}-\d{2}-\d{2}\.md)$/;

function doPost(e) {
  var props = PropertiesService.getScriptProperties();
  var codes = (props.getProperty('CODES') || '').split(',').map(function (s) { return s.trim(); }).filter(String);
  var body;
  try {
    body = JSON.parse(e.postData.contents);
  } catch (err) {
    return reply(false, 'not json');
  }
  if (codes.indexOf(body.code) < 0) return reply(false, 'unknown code');
  if (!NAME.test(body.name || '')) return reply(false, 'bad name');
  if (typeof body.text !== 'string' || body.text.length > MAX_BYTES) return reply(false, 'bad size');

  var root = DriveApp.getFolderById(props.getProperty('FOLDER_ID'));
  // one folder per tester: the random id the tutor keeps ("t-" and eight hex digits), else the code
  var who = /^t-[0-9a-f]{8}$/.test(body.who || '') ? body.who : body.code;
  var inside = root.getFoldersByName(who);
  var folder = inside.hasNext() ? inside.next() : root.createFolder(who);
  var same = folder.getFilesByName(body.name);
  while (same.hasNext()) same.next().setTrashed(true); // a day sent again replaces the earlier copy
  folder.createFile(body.name, body.text, MimeType.PLAIN_TEXT);
  return reply(true, '');
}

function reply(ok, why) {
  return ContentService.createTextOutput(JSON.stringify({ ok: ok, why: why })).setMimeType(ContentService.MimeType.JSON);
}
