// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it, test } from 'vitest';
import {
  COMMANDS,
  checkQuickReply,
  completion,
  execute,
  findCommand,
  isCommand,
  matchPersona,
  parseRange,
  parseCommands,
  setExtraCommands,
  suggest,
  type CommandHost,
} from './commands';

function calls(text: string) {
  const p = parseCommands(text);
  if (!p.ok) throw new Error(p.error);
  return p.calls;
}

function error(text: string) {
  const p = parseCommands(text);
  if (p.ok) throw new Error(`${text} parsed`);
  return p;
}

/** Records what the commands asked the chat to do. */
function fakeHost(fail?: string): { host: CommandHost; log: string[] } {
  const log: string[] = [];
  const step = (s: string) => {
    if (fail && s.startsWith(fail)) return Promise.reject(new Error(`${s} failed`));
    log.push(s);
    return Promise.resolve();
  };
  const host: CommandHost = {
    generate: (kind, instruction) => step(`generate ${kind}${instruction ? `: ${instruction}` : ''}`),
    regenerate: () => step('regenerate'),
    revise: (instruction) => step(`revise: ${instruction}`),
    swipe: (to) => step(`swipe ${typeof to === 'string' ? to : to.index}`),
    stop: () => step('stop'),
    persona: (name) => step(`persona ${name}`),
    sendAs: (who, text) => step(`${who}: ${text}`),
    send: (text) => step(`send: ${text}`),
    setHidden: (range, hidden) => step(`${hidden ? 'hide' : 'unhide'} ${JSON.stringify(range)}`),
    fixGrammar: (range, mine) => step(`fix ${JSON.stringify(range)}${mine ? ' and mine' : ''}`),
    help: () => void log.push('help'),
  };
  return { host, log };
}

describe('the command table', () => {
  it('covers what the chat buttons do, each with a line of help', () => {
    for (const name of ['continue', 'regenerate', 'swipe', 'persona', 'narrator', 'system', 'help']) {
      expect(findCommand(name)?.help, name).toBeTruthy();
    }
  });

  it('has no name or alias twice', () => {
    const names = COMMANDS.flatMap((c) => [c.name, ...c.aliases]);
    expect(new Set(names).size).toBe(names.length);
  });
});

describe('parseCommands', () => {
  it('reads a command, its alias and its argument', () => {
    expect(calls('/continue')).toEqual([{ name: 'continue', arg: '' }]);
    expect(calls('  /CONT  ')).toEqual([{ name: 'continue', arg: '' }]);
    expect(calls('/sys  The lights go out. ')).toEqual([{ name: 'system', arg: 'The lights go out.' }]);
    expect(calls('/persona Dana Scully')).toEqual([{ name: 'persona', arg: 'Dana Scully' }]);
    expect(calls('/persona')).toEqual([{ name: 'persona', arg: '' }]);
  });

  it('refuses an unknown command and says nothing was sent', () => {
    const e = error('/dance wildly');
    expect(e.kind).toBe('unknown');
    expect(e.error).toContain('/dance');
    expect(e.error).toContain('Nothing was sent');
    expect(error('/').kind).toBe('usage');
    expect(error('/ continue').kind).toBe('usage');
  });

  it('checks arguments', () => {
    expect(error('/narrator').kind).toBe('usage');
    expect(error('/continue now').kind).toBe('usage');
    expect(error('/swipe sideways').kind).toBe('usage');
    expect(calls('/swipe 3')).toEqual([{ name: 'swipe', arg: '3' }]);
  });

  it('runs several commands from lines or pipes', () => {
    expect(calls('/narrator Night falls. | /reply')).toEqual([
      { name: 'narrator', arg: 'Night falls.' },
      { name: 'reply', arg: '' },
    ]);
    expect(calls('/narrator Night falls.\n/continue').map((c) => c.name)).toEqual(['narrator', 'continue']);
  });

  it('keeps more lines and a bare pipe inside the text', () => {
    expect(calls('/narrator One.\nTwo | three.')).toEqual([{ name: 'narrator', arg: 'One.\nTwo | three.' }]);
  });

  it('is all or nothing: one bad command stops the whole line', () => {
    expect(error('/narrator Fine. | /setvar key=x 1').kind).toBe('unknown');
  });

  it('refuses STscript that needs more than the built-in commands', () => {
    for (const script of ['/narrator {{getvar::mood}}', '/system compact=true Quiet.', '/narrator {: /echo hi :}', '/send hi | /narrator {{pipe}}']) {
      const e = error(script);
      expect(e.kind, script).toBe('unsupported');
      expect(e.error).toContain('was not run because');
      expect(e.error).not.toContain('STscript');
    }
  });

  it('lets /send carry any text, slash and braces included', () => {
    expect(calls('/send /shrug {{char}}')).toEqual([{ name: 'send', arg: '/shrug {{char}}' }]);
  });

  it('knows a message from a command', () => {
    expect(isCommand('/help')).toBe(true);
    expect(isCommand('  /help')).toBe(true);
    expect(isCommand('and/or')).toBe(false);
    expect(error('hello').kind).toBe('usage');
  });
});

describe('suggest', () => {
  it('lists everything for a lone slash and filters as the name is typed', () => {
    expect(suggest('/')).toEqual(COMMANDS);
    expect(suggest('/s')!.map((c) => c.name)).toEqual(['swipe', 'stop', 'system', 'send']);
    expect(suggest('/SW')!.map((c) => c.name)).toEqual(['swipe']);
    expect(suggest('/regen')!.map((c) => c.name)).toEqual(['regenerate']);
    expect(suggest('/zzz')).toEqual([]);
  });

  it('finds a command by its alias, after names that match', () => {
    expect(suggest('/t')!.map((c) => c.name)).toEqual(['reply']);
    expect(suggest('/n')!.map((c) => c.name)).toEqual(['narrator']);
  });

  it('steps aside once the name is done or the text is a message', () => {
    expect(suggest('/narrator ')).toBeNull();
    expect(suggest('hello')).toBeNull();
    expect(suggest('')).toBeNull();
    expect(suggest(' /')).toBeNull();
  });

  it('completes with a space only when an argument can follow', () => {
    expect(completion(findCommand('continue')!)).toBe('/continue');
    expect(completion(findCommand('narrator')!)).toBe('/narrator ');
  });
});

describe('execute', () => {
  it('maps each command to the same action its button uses', async () => {
    const { host, log } = fakeHost();
    const lines = ['/continue', '/regenerate', '/swipe', '/swipe left', '/swipe new', '/swipe 2', '/reply', '/impersonate', '/impersonate Bow to her.', '/guide She refuses.', '/revise Shorter.', '/stop', '/persona Ana', '/persona', '/narrator Rain.', '/system Scene two.', '/send Hi there', '/help'];
    for (const l of lines) expect(await execute(l, host), l).toBeNull();
    expect(log).toEqual([
      'generate continue',
      'regenerate',
      'swipe next',
      'swipe left',
      'swipe new',
      'swipe 1',
      'generate new',
      'generate impersonate',
      'generate impersonate: Bow to her.',
      'generate new: She refuses.',
      'revise: Shorter.',
      'stop',
      'persona Ana',
      'persona null',
      'narrator: Rain.',
      'system: Scene two.',
      'send: Hi there',
      'help',
    ]);
  });

  it('does nothing at all for a line that does not parse', async () => {
    const { host, log } = fakeHost();
    expect(await execute('/narrator Rain. | /nope', host)).toContain('/nope');
    expect(await execute('/narrator {{roll:d20}}', host)).toContain('{{macro}}');
    expect(log).toEqual([]);
  });

  it('stops at the first action that fails and reports it', async () => {
    const { host, log } = fakeHost('generate');
    expect(await execute('/narrator Rain. | /reply | /system Later.', host)).toBe('generate new failed');
    expect(log).toEqual(['narrator: Rain.']);
  });
});

describe('checkQuickReply', () => {
  it('runs text and built-in commands', () => {
    expect(checkQuickReply('*waves at {{char}}*')).toEqual({ runnable: true, command: false });
    expect(checkQuickReply('/continue')).toEqual({ runnable: true, command: true });
  });

  it('holds back scripts and empty buttons with a reason', () => {
    for (const text of ['/setvar key=hp 10 | /echo {{getvar::hp}}', '/gen Describe the room | /sys {{pipe}}', '   ']) {
      const r = checkQuickReply(text);
      expect(r.runnable, text).toBe(false);
      if (!r.runnable) expect(r.reason).not.toBe('');
    }
    const script = checkQuickReply('/setvar key=hp 10');
    expect(!script.runnable && script.reason).toBe('There is no command /setvar.');
  });
});

describe('matchPersona', () => {
  const personas = [{ name: 'Ana' }, { name: 'Anabel' }, { name: 'Bo' }];

  it('prefers an exact name, then a single start', () => {
    expect(matchPersona(personas, 'ana')).toEqual({ name: 'Ana' });
    expect(matchPersona(personas, 'b')).toEqual({ name: 'Bo' });
  });

  it('explains a miss or a tie', () => {
    expect(matchPersona(personas, 'an')).toContain('More than one');
    expect(matchPersona(personas, 'zed')).toContain('Ana, Anabel, Bo');
    expect(matchPersona([], 'zed')).toContain('Settings');
  });
});

describe('/hide and /unhide', () => {
  it('reads a number, a range, all, or nothing', () => {
    expect(parseRange('')).toBe('last');
    expect(parseRange('ALL')).toBe('all');
    expect(parseRange('3')).toEqual({ from: 3, to: 3 });
    expect(parseRange('2 - 5')).toEqual({ from: 2, to: 5 });
    for (const bad of ['0', '5-2', 'x', '1-', '-3']) expect(parseRange(bad), bad).toBeNull();
  });

  it('refuses a bad range and runs nothing', () => {
    expect(error('/hide 5-2').kind).toBe('usage');
    expect(error('/unhide soon').kind).toBe('usage');
  });

  it('asks the host to hide and show', async () => {
    const { host, log } = fakeHost();
    expect(await execute('/hide 2-4 | /unhide | /hide all', host)).toBeNull();
    expect(log).toEqual(['hide {"from":2,"to":4}', 'unhide "last"', 'hide "all"']);
  });
});

describe('/fix-grammar', () => {
  it('takes messages by number, and those of the user when told', async () => {
    const { host, log } = fakeHost();
    expect(await execute('/fix-grammar 10-40 | /fix-grammar 7 user | /fix-grammar ALL User', host)).toBeNull();
    expect(log).toEqual(['fix {"from":10,"to":40}', 'fix {"from":7,"to":7} and mine', 'fix "all" and mine']);
  });

  it('refuses anything else and runs nothing', async () => {
    const { host, log } = fakeHost();
    for (const bad of ['', ' 5-2', ' 0', ' x', ' user', ' 1-3 users', ' 3 4']) {
      expect(await execute(`/fix-grammar${bad}`, host), bad).toContain('/fix-grammar number | from-to | all [user]');
    }
    expect(log).toEqual([]);
  });
});

test('commands of extensions are listed and run, and never replace a built-in one', async () => {
  const extra = (name: string) => ({ name, aliases: [], arg: 'optional' as const, usage: `/${name}`, help: 'x' });
  setExtraCommands(() => [extra('wordcount'), extra('stop')]);
  try {
    expect(suggest('/word')?.map((c) => c.name)).toEqual(['wordcount']);
    expect(findCommand('stop')?.arg).toBe('none');
    const ran: string[] = [];
    const host = { extension: async (name: string, arg: string) => void ran.push(`${name} ${arg}`) } as unknown as CommandHost;
    expect(await execute('/wordcount all', host)).toBeNull();
    expect(ran).toEqual(['wordcount all']);
  } finally {
    setExtraCommands(() => []);
  }
  expect(await execute('/wordcount', {} as CommandHost)).toContain('wordcount');
});

test('an extension command is found by its aliases and takes the names it lists', () => {
  setExtraCommands(() => [{ name: 'dice', aliases: ['d'], arg: 'optional', usage: '/dice', help: 'x', named: ['quiet'] }]);
  try {
    expect(findCommand('D')?.name).toBe('dice');
    expect(calls('/d quiet=true 2d6')).toMatchObject([{ arg: 'quiet=true 2d6' }]);
    expect(error('/d loud=true 2d6').error).toContain('loud');
  } finally {
    setExtraCommands(() => []);
  }
});
