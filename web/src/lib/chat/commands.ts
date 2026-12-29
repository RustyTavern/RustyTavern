// SPDX-License-Identifier: AGPL-3.0-or-later
// Slash commands (UI-07): the parser and the runner, with no I/O. A command
// is a typed way to press a button: the runner only calls the host, and the
// host is the same set of functions the chat's buttons call, so commands add
// no second path to change state.
//
// This is not an STscript interpreter. A line that needs more than the
// built-in commands (pipes that carry values, variables, macros, closures,
// named arguments) is refused whole and nothing in it runs.

import { t } from '../i18n/index.svelte';

export interface CommandSpec {
  name: string;
  aliases: string[];
  /** Whether text after the name is needed, allowed or refused. */
  arg: 'none' | 'optional' | 'required';
  /** The command as typed, with its argument. */
  readonly usage: string;
  /** One line shown in the command list. */
  readonly help: string;
  /** Names it takes as `name=value` before its argument. */
  named?: string[];
}

/** A command whose help (and usage, when it takes text) reads the catalog each time, so it follows the locale. */
function spec(name: string, aliases: string[], arg: CommandSpec['arg'], help: () => string, usage?: () => string): CommandSpec {
  return {
    name,
    aliases,
    arg,
    get usage() {
      return usage ? usage() : `/${name}`;
    },
    get help() {
      return help();
    },
  };
}

export const COMMANDS: CommandSpec[] = [
  spec('continue', ['cont'], 'none', () => t('commands.continue.help')),
  spec('regenerate', ['regen'], 'none', () => t('terms.swipe.regenerateHelp')),
  spec('swipe', [], 'optional', () => t('terms.swipe.commandHelp'), () => t('terms.swipe.commandUsage')),
  spec('reply', ['trigger'], 'none', () => t('commands.reply.help')),
  spec('guide', [], 'required', () => t('commands.guide.help'), () => t('commands.guide.usage')),
  spec('revise', [], 'required', () => t('terms.swipe.reviseHelp'), () => t('commands.revise.usage')),
  spec('impersonate', [], 'optional', () => t('commands.impersonate.help'), () => t('commands.impersonate.usage')),
  spec('stop', [], 'none', () => t('commands.stop.help')),
  spec('persona', [], 'optional', () => t('commands.persona.help'), () => t('commands.persona.usage')),
  spec('narrator', ['nar'], 'required', () => t('commands.narrator.help'), () => t('commands.narrator.usage')),
  spec('system', ['sys'], 'required', () => t('commands.system.help'), () => t('commands.system.usage')),
  spec('send', [], 'required', () => t('commands.send.help'), () => t('commands.send.usage')),
  spec('hide', [], 'optional', () => t('commands.hide.help'), () => t('commands.hide.usage')),
  spec('unhide', [], 'optional', () => t('commands.unhide.help'), () => t('commands.unhide.usage')),
  spec('fix-grammar', [], 'required', () => t('commands.fixGrammar.help'), () => t('commands.fixGrammar.usage')),
  spec('help', ['?'], 'none', () => t('commands.help.help')),
];

const BY_NAME = new Map<string, CommandSpec>();
for (const c of COMMANDS) {
  BY_NAME.set(c.name, c);
  for (const a of c.aliases) BY_NAME.set(a, c);
}

let extra: () => CommandSpec[] = () => [];

/** Adds the commands of extensions; read each time, so they can come and go. */
export function setExtraCommands(list: () => CommandSpec[]): void {
  extra = list;
}

/** The built-in commands, then those of extensions. */
export function allCommands(): CommandSpec[] {
  return [...COMMANDS, ...extra()];
}

/** A built-in command wins over an extension's with the same name. */
export function findCommand(name: string): CommandSpec | undefined {
  const n = name.toLowerCase();
  return BY_NAME.get(n) ?? extra().find((c) => c.name === n || c.aliases.includes(n));
}

export interface Call {
  /** The command's main name, never an alias. */
  name: string;
  arg: string;
}

export type ParseError = {
  ok: false;
  /** `unknown`: no such command. `unsupported`: needs STscript. `usage`: wrong argument. */
  kind: 'unknown' | 'unsupported' | 'usage';
  error: string;
  /** For `unknown`: the name that is not a command. */
  word?: string;
};
export type ParseResult = { ok: true; calls: Call[] } | ParseError;

/** Which messages a command acts on: numbers count from the first message, 1-based. */
export type Range = 'last' | 'all' | { from: number; to: number };

export function parseRange(arg: string): Range | null {
  const a = arg.trim().toLowerCase();
  if (a === '') return 'last';
  if (a === 'all') return 'all';
  const m = /^(\d+)(?:\s*-\s*(\d+))?$/.exec(a);
  if (!m) return null;
  const from = Number(m[1]);
  const to = m[2] === undefined ? from : Number(m[2]);
  return from >= 1 && to >= from ? { from, to } : null;
}

/** What follows `/fix-grammar`: the messages, and `user` to fix those of the user too. */
export function parseFix(arg: string): { range: Range; mine: boolean } | null {
  const which = arg.trim().replace(/\s+user$/i, '');
  const range = which === '' ? null : parseRange(which);
  return range && { range, mine: which !== arg.trim() };
}

/** Text that is a command line and not a message. */
export function isCommand(text: string): boolean {
  return text.trimStart().startsWith('/');
}

const fail = (kind: ParseError['kind'], error: string): ParseError => ({ ok: false, kind, error });

/**
 * Splits a line into commands. A new command starts at a line that begins
 * with `/`, or after a `|` that is followed by `/`. Anything else, such as
 * more lines of narrator text or a `|` inside it, stays in the argument.
 */
function split(text: string): string[] {
  const out: string[] = [];
  for (const line of text.trim().split('\n')) {
    if (line.trimStart().startsWith('/') || out.length === 0) {
      const parts = line.split(/\s*\|\s*(?=\/)/);
      out.push(...parts);
    } else {
      out[out.length - 1] += '\n' + line;
    }
  }
  return out.map((s) => s.trim()).filter((s) => s !== '');
}

/** Script syntax that the built-in commands do not cover, by what gives it away. */
function scriptSyntax(segment: string, arg: string, named: string[] = []): string | null {
  if (segment.includes('{{')) return t('commands.error.why.macro', { macro: '{{macro}}' });
  if (segment.includes('{:') || segment.includes(':}')) return t('commands.error.why.block');
  const name = /^([A-Za-z_][\w-]*)=\S/.exec(arg)?.[1];
  if (name !== undefined && !named.includes(name)) return t('commands.error.why.named', { name });
  return null;
}

/** Parses a command line. Every command in it must be valid, or none runs. */
export function parseCommands(text: string): ParseResult {
  if (!isCommand(text)) return fail('usage', t('commands.error.notCommand'));
  const calls: Call[] = [];
  for (const segment of split(text)) {
    const m = /^\/(\S*)\s*([\s\S]*)$/.exec(segment);
    const word = m?.[1] ?? '';
    const arg = (m?.[2] ?? '').trim();
    if (!m || word === '') return fail('usage', t('commands.error.noName'));
    const spec = findCommand(word);
    if (!spec) {
      return {
        ...fail('unknown', t('commands.error.unknown', { word })),
        word,
      };
    }
    // A message sent as written may hold anything; only commands are checked.
    const why = spec.name === 'send' ? null : scriptSyntax(segment, arg, spec.named);
    if (why) return fail('unsupported', t('commands.error.unsupported', { word, why }));
    if (spec.arg === 'none' && arg !== '') return fail('usage', t('commands.error.noArg', { name: spec.name, usage: spec.usage }));
    if (spec.arg === 'required' && arg === '') return fail('usage', t('commands.error.needsArg', { name: spec.name, usage: spec.usage }));
    if (spec.name === 'swipe' && !/^(|left|right|next|previous|prev|new|\d+)$/i.test(arg)) {
      return fail('usage', t('commands.error.badArg', { name: spec.name, arg, usage: spec.usage }));
    }
    if ((spec.name === 'hide' || spec.name === 'unhide') && parseRange(arg) === null) {
      return fail('usage', t('commands.error.badArg', { name: spec.name, arg, usage: spec.usage }));
    }
    if (spec.name === 'fix-grammar' && parseFix(arg) === null) {
      return fail('usage', t('commands.error.badArg', { name: spec.name, arg, usage: spec.usage }));
    }
    calls.push({ name: spec.name, arg });
  }
  if (calls.length === 0) return fail('usage', t('commands.error.noName'));
  return { ok: true, calls };
}

/**
 * The commands to list while a name is being typed: everything for a lone
 * `/`, then names and aliases that start with what follows. `null` once the
 * text is no longer a single command name (a space was typed, or it is not
 * a command).
 */
export function suggest(text: string): CommandSpec[] | null {
  const m = /^\/(\S*)$/.exec(text);
  if (!m) return null;
  const typed = (m[1] ?? '').toLowerCase();
  const all = allCommands();
  const starts = all.filter((c) => c.name.startsWith(typed));
  const alias = all.filter((c) => !c.name.startsWith(typed) && c.aliases.some((a) => a.startsWith(typed)));
  return [...starts, ...alias];
}

/** What picking a command from the list puts in the message box. */
export function completion(spec: CommandSpec): string {
  return spec.arg === 'none' ? `/${spec.name}` : `/${spec.name} `;
}

/** Whether a quick reply can run, and if not, why. */
export type Runnable = { runnable: true; command: boolean } | { runnable: false; reason: string };

/**
 * Checks a quick reply's text. A command must be made of built-in commands
 * only, or it is held back instead of run blindly, and the message box
 * does not offer it. Plain text is a message like any typed one.
 */
export function checkQuickReply(text: string): Runnable {
  if (text.trim() === '') return { runnable: false, reason: t('commands.quickReply.empty') };
  if (!isCommand(text)) return { runnable: true, command: false };
  const p = parseCommands(text);
  if (p.ok) return { runnable: true, command: true };
  if (p.kind === 'unknown') return { runnable: false, reason: t('commands.quickReply.unknown', { word: p.word ?? '' }) };
  return { runnable: false, reason: p.error };
}

/**
 * What a command may do. The chat view implements each of these with the
 * function behind the matching button, so every change is the same
 * operation (with its `op_id` and base revision) whichever way it started.
 * A function throws an `Error` with a message for the user when it cannot
 * do its job.
 */
export interface CommandHost {
  /** `instruction` says what this one reply should do. */
  generate(kind: 'new' | 'continue' | 'impersonate', instruction?: string): Promise<void>;
  regenerate(): Promise<void>;
  /** Writes the last reply again with this change, as a new swipe. */
  revise(instruction: string): Promise<void>;
  /** `next` writes a new swipe when the last one is showing. `index` counts from 0. */
  swipe(to: 'left' | 'next' | 'new' | { index: number }): Promise<void>;
  stop(): Promise<void>;
  /** `null` goes back to the default persona. */
  persona(name: string | null): Promise<void>;
  sendAs(who: 'narrator' | 'system', text: string): Promise<void>;
  send(text: string): Promise<void>;
  /** Hides or shows messages. Throws when the range holds no message. */
  setHidden(range: Range, hidden: boolean): Promise<void>;
  /** Fixes the grammar of these messages, `mine` for the user's own too. Throws when there is nothing to fix. */
  fixGrammar(range: Range, mine: boolean): Promise<void>;
  help(): void;
  /** Runs an extension's command. */
  extension?(name: string, arg: string): Promise<void>;
}

/** Runs parsed commands in order. The first failure stops the rest. */
export async function runCommands(calls: Call[], host: CommandHost): Promise<void> {
  for (const c of calls) {
    switch (c.name) {
      case 'continue':
        await host.generate('continue');
        break;
      case 'reply':
        await host.generate('new');
        break;
      case 'impersonate':
        await host.generate('impersonate', c.arg || undefined);
        break;
      case 'guide':
        await host.generate('new', c.arg);
        break;
      case 'revise':
        await host.revise(c.arg);
        break;
      case 'regenerate':
        await host.regenerate();
        break;
      case 'swipe': {
        const a = c.arg.toLowerCase();
        if (a === '' || a === 'right' || a === 'next') await host.swipe('next');
        else if (a === 'left' || a === 'previous' || a === 'prev') await host.swipe('left');
        else if (a === 'new') await host.swipe('new');
        else await host.swipe({ index: Number(a) - 1 });
        break;
      }
      case 'stop':
        await host.stop();
        break;
      case 'persona':
        await host.persona(c.arg === '' ? null : c.arg);
        break;
      case 'narrator':
      case 'system':
        await host.sendAs(c.name, c.arg);
        break;
      case 'send':
        await host.send(c.arg);
        break;
      case 'hide':
      case 'unhide':
        await host.setHidden(parseRange(c.arg) ?? 'last', c.name === 'hide');
        break;
      case 'fix-grammar': {
        const { range, mine } = parseFix(c.arg)!;
        await host.fixGrammar(range, mine);
        break;
      }
      case 'help':
        host.help();
        break;
      default:
        // It was there when the line was parsed; its extension may have gone since.
        if (!host.extension || !findCommand(c.name)) throw new Error(t('commands.error.notRunnable', { name: c.name }));
        await host.extension(c.name, c.arg);
    }
  }
}

/**
 * Parses and runs a command line. Resolves the message to show when it did
 * not run or stopped part way, `null` when everything ran.
 */
export async function execute(text: string, host: CommandHost): Promise<string | null> {
  const p = parseCommands(text);
  if (!p.ok) return p.error;
  try {
    await runCommands(p.calls, host);
    return null;
  } catch (e) {
    return e instanceof Error ? e.message : String(e);
  }
}

/** Picks a persona by name: an exact match first, then a single name that starts with it. */
export function matchPersona<T extends { name: string }>(personas: T[], name: string): T | string {
  const want = name.trim().toLowerCase();
  const exact = personas.filter((p) => p.name.toLowerCase() === want);
  if (exact.length >= 1) return exact[0]!;
  const starts = personas.filter((p) => p.name.toLowerCase().startsWith(want));
  if (starts.length === 1) return starts[0]!;
  if (starts.length > 1) return t('commands.personaMatch.ambiguous', { name, names: starts.map((p) => p.name).join(', ') });
  const all = personas.map((p) => p.name).join(', ');
  return all ? t('commands.personaMatch.unknown', { name, names: all }) : t('commands.personaMatch.none', { name });
}
