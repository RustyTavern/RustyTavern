// SPDX-License-Identifier: AGPL-3.0-or-later
// Reads what a person typed about a program that is an MCP server, and the
// folder of a skill.

import type { SkillFile } from './api/types';

/** One argument per line, as it is, without empty lines. */
export function readArgs(text: string): string[] {
  return text.split(/\r?\n/).filter((l) => l.trim() !== '');
}

/** `NAME=value` lines, or the first line that is not one. */
export function readEnv(text: string): Record<string, string> | string {
  const out: Record<string, string> = {};
  for (const line of text.split(/\r?\n/)) {
    if (line.trim() === '') continue;
    const m = /^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=(.*)$/.exec(line);
    if (!m) return line.trim();
    out[m[1]!] = m[2]!.trim();
  }
  return out;
}

/** As in `rt-ext/src/skills.rs`. */
const MAX_BYTES = 2 * 1024 * 1024;

/** The text files of a chosen folder and how many others there were, or null
 *  when it is too large to be a skill. */
export async function readSkill(files: File[]): Promise<{ files: SkillFile[]; skipped: number } | null> {
  const path = (f: File) => f.webkitRelativePath || f.name;
  // Hidden files and folders, such as `.git`, are not part of a skill.
  const own = files.filter((f) => !path(f).split('/').some((p) => p.startsWith('.')));
  const out: SkillFile[] = [];
  let bytes = 0;
  let skipped = 0;
  for (const f of own) {
    const looksBinary = /\.(png|jpe?g|gif|webp|pdf|zip|gz|woff2?|ttf|otf|mp[34]|exe|dll|so)$/i.test(f.name);
    if (!looksBinary && (bytes += f.size) > MAX_BYTES) return null;
    const text = looksBinary ? null : await f.text();
    if (text === null || /[\0\ufffd]/.test(text)) skipped += 1;
    else out.push({ path: path(f), text });
  }
  return { files: out, skipped };
}
