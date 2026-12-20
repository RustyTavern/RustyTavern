// SPDX-License-Identifier: AGPL-3.0-or-later
// Deterministic fake chats so every engine renders the same content.
const words = 'the old tavern door creaked open and rain followed her inside while the fire hissed low she shook her cloak and looked around for a quiet table near the hearth where nobody would ask questions about the sword on her back'.split(' ');
function rng(seed) { let x = seed >>> 0 || 1; return () => ((x = (x * 1664525 + 1013904223) >>> 0) / 4294967296); }
export function makeChat(tab, count) {
  const r = rng(tab * 7919 + 1);
  const msgs = [];
  for (let i = 0; i < count; i++) {
    const n = 30 + Math.floor(r() * 90);
    let text = '';
    for (let w = 0; w < n; w++) text += words[Math.floor(r() * words.length)] + (w % 17 === 16 ? '.\n\n' : ' ');
    msgs.push({ id: i, user: i % 2 === 0, name: i % 2 === 0 ? 'You' : `Character ${tab + 1}`, text: text.replace(/\*?(\w+) (\w+)\*?/, '*$1 $2*') });
  }
  return msgs;
}
