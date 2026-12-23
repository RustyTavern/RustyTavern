// SPDX-License-Identifier: AGPL-3.0-or-later
import { expect, it } from 'vitest';
import { readArgs, readEnv, readSkill } from './mcp';

it('reads arguments and variables line by line', () => {
  expect(readArgs('-y\n\n--dir=/my files\r\n')).toEqual(['-y', '--dir=/my files']);
  expect(readEnv('A=1\n\n B_2 = x=y ')).toEqual({ A: '1', B_2: 'x=y' });
  expect(readEnv('A=1\nexport B=2')).toBe('export B=2');
});

function file(path: string, body: BlobPart): File {
  const f = new File([body], path.split('/').at(-1)!);
  Object.defineProperty(f, 'webkitRelativePath', { value: path.includes('/') ? path : '' });
  return f;
}

it('takes the text files of a skill folder', async () => {
  const got = await readSkill([file('a/SKILL.md', 'Hi'), file('a/.git/HEAD', 'x'), file('a/pic.png', 'x'), file('a/data', new Uint8Array([0, 1]))]);
  expect(got).toEqual({ files: [{ path: 'a/SKILL.md', text: 'Hi' }], skipped: 2 });
  expect(await readSkill([file('a/big.txt', 'x'.repeat(2 * 1024 * 1024 + 1))])).toBeNull();
});
