// A canvas card is a piece of markdown drawn by the reading renderer, one block after another, with no line numbers on
// what it draws. The lines named in a goto are found by cutting the text into the same blocks: a heading, a paragraph,
// a displayed formula ($$ ... $$), a fenced code block, a table, a list each are one block, and the nth block of the
// text is the nth drawn section of the card.

function blocksOf(text) {
  const lines = String(text).split('\n');
  const blocks = [];
  let start = null;
  let closing = null; // what ends the fence or the formula we are inside
  const end = (at) => {
    if (start !== null) blocks.push({ start, end: at });
    start = null;
  };
  lines.forEach((line, i) => {
    if (closing) {
      if (line.trim().startsWith(closing)) {
        closing = null;
        end(i);
      }
      return;
    }
    if (!line.trim()) return end(i - 1);
    const fence = line.trim().match(/^(```+|~~~+|\$\$)/);
    if (fence && !/^\$\$.+\$\$$/.test(line.trim())) {
      end(i - 1);
      start = i;
      closing = fence[1];
      return;
    }
    if (/^#{1,6}\s/.test(line)) {
      end(i - 1);
      blocks.push({ start: i, end: i });
      return;
    }
    if (start === null) start = i;
  });
  end(lines.length - 1);
  return blocks;
}

// Indexes of the blocks that hold any of the lines from..to (0-based, inclusive).
function blocksHolding(blocks, from, to) {
  return blocks.flatMap((b, i) => (b.start <= to && b.end >= from ? [i] : []));
}

// The drawn blocks of a card, in the order of the text: the children of the sizer; a wrapper section is opened into its
// blocks, and the pusher (which only makes the page tall) is no block.
function drawnBlocks(sizer) {
  const out = [];
  for (const child of sizer.children) {
    if (child.classList.contains('markdown-preview-pusher')) continue;
    if (child.classList.contains('markdown-preview-section')) out.push(...child.children);
    else out.push(child);
  }
  return out;
}

module.exports = { blocksOf, blocksHolding, drawnBlocks };
