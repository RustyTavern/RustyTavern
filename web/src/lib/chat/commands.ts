// SPDX-License-Identifier: AGPL-3.0-or-later
// Slash commands (UI-07): the parser and the runner, with no I/O. A command
// is a typed way to press a button: the runner only calls the host, and the
// host is the same set of functions the chat's buttons call, so commands add
// no second path to change state.
//
// This is not an STscript interpreter. A line that needs more than the
// built-in commands (pipes that carry values, variables, macros, closures,
// named arguments) is refused whole and nothing in it runs.

export interface CommandSpec {
  name: string;
  aliases: string[];
  /** Whether text after the name is needed, allowed or refused. */
  arg: 'none' | 'optional' | 'required';
  /** The command as typed, with its argument. */
  usage: string;
  /** One line shown in the command list. */
  help: string;
}

export const COMMANDS: CommandSpec[] = [
  { name: 'continue', aliases: ['cont'], arg: 'none', usage: '/continue', help: 'Continue the last reply.' },
  { name: 'regenerate', aliases: ['regen'], arg: 'none', usage: '/regenerate', help: 'Write the last reply again as a new swipe.' },
  { name: 'swipe', aliases: [], arg: 'optional', usage: '/swipe [left|right|new|number]', help: 'Show another swipe of the last reply. With nothing after it, the next one.' },
  { name: 'reply', aliases: ['trigger'], arg: 'none', usage: '/reply', help: 'Ask for a new reply without sending a message.' },
  { name: 'impersonate', aliases: [], arg: 'none', usage: '/impersonate', help: 'Write my reply for me, into the message box.' },
  { name: 'stop', aliases: [], arg: 'none', usage: '/stop', help: 'Stop the reply being written.' },
  { name: 'persona', aliases: [], arg: 'optional', usage: '/persona [name]', help: 'Speak as this persona in this chat. With no name, go back to your default.' },
  { name: 'narrator', aliases: ['nar'], arg: 'required', usage: '/narrator text', help: 'Send the text as the narrator.' },
  { name: 'system', aliases: ['sys'], arg: 'required', usage: '/system text', help: 'Send the text as a system note.' },
  { name: 'send', aliases: [], arg: 'required', usage: '/send text', help: 'Send the text as you, even if it starts with a slash.' },
  { name: 'help', aliases: ['?'], arg: 'none', usage: '/help', help: 'Show this list.' },
];

const BY_NAME = new Map<string, CommandSpec>();
for (const c of COMMANDS) {
  BY_NAME.set(c.name, c);
  for (const a of c.aliases) BY_NAME.set(a, c);
}

export function findCommand(name: string): CommandSpec | undefined {
  return BY_NAME.get(name.toLowerCase());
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

/** STscript that the built-in commands do not cover, by what gives it away. */
function stscript(segment: string, arg: string): string | null {
  if (segment.includes('{{')) return 'it uses a {{macro}}';
  if (segment.includes('{:') || segment.includes(':}')) return 'it uses a script block';
  if (/^[A-Za-z_][\w-]*=\S/.test(arg)) return `it uses a named argument (${arg.split(/[=\s]/, 1)[0]}=...)`;
  return null;
}

const NEEDS_STSCRIPT = 'RustyTavern runs its built-in commands only, not full STscript';

/** Parses a command line. Every command in it must be valid, or none runs. */
export function parseCommands(text: string): ParseResult {
  if (!isCommand(text)) return fail('usage', 'A command starts with a slash, for example /help.');
  const calls: Call[] = [];
  for (const segment of split(text)) {
    const m = /^\/(\S*)\s*([\s\S]*)$/.exec(segment);
    const word = m?.[1] ?? '';
    const arg = (m?.[2] ?? '').trim();
    if (!m || word === '') return fail('usage', 'Type a command name after the slash, for example /help.');
    const spec = findCommand(word);
    if (!spec) {
      return {
        ...fail('unknown', `There is no command /${word}. Nothing was sent. Type /help to see the commands, or /send to send text that starts with a slash.`),
        word,
      };
    }
    // A message sent as written may hold anything; only commands are checked.
    const why = spec.name === 'send' ? null : stscript(segment, arg);
    if (why) return fail('unsupported', `/${word} cannot run here because ${why}. ${NEEDS_STSCRIPT}.`);
    if (spec.arg === 'none' && arg !== '') return fail('usage', `/${spec.name} takes nothing after it. Usage: ${spec.usage}`);
    if (spec.arg === 'required' && arg === '') return fail('usage', `/${spec.name} needs text after it. Usage: ${spec.usage}`);
    if (spec.name === 'swipe' && !/^(|left|right|next|previous|prev|new|\d+)$/i.test(arg)) {
      return fail('usage', `/swipe does not understand "${arg}". Usage: ${spec.usage}`);
    }
    calls.push({ name: spec.name, arg });
  }
  if (calls.length === 0) return fail('usage', 'Type a command name after the slash, for example /help.');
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
  const starts = COMMANDS.filter((c) => c.name.startsWith(typed));
  const alias = COMMANDS.filter((c) => !c.name.startsWith(typed) && c.aliases.some((a) => a.startsWith(typed)));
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
 * only, or it is held back instead of run blindly. Plain text is a message
 * like any typed one.
 */
export function checkQuickReply(text: string): Runnable {
  if (text.trim() === '') return { runnable: false, reason: 'It has no text.' };
  if (!isCommand(text)) return { runnable: true, command: false };
  const p = parseCommands(text);
  if (p.ok) return { runnable: true, command: true };
  if (p.kind === 'unknown') return { runnable: false, reason: `It uses /${p.word}, which is not a built-in command. ${NEEDS_STSCRIPT}.` };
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
  generate(kind: 'new' | 'continue' | 'impersonate'): Promise<void>;
  regenerate(): Promise<void>;
  /** `next` writes a new swipe when the last one is showing. `index` counts from 0. */
  swipe(to: 'left' | 'next' | 'new' | { index: number }): Promise<void>;
  stop(): Promise<void>;
  /** `null` goes back to the default persona. */
  persona(name: string | null): Promise<void>;
  sendAs(who: 'narrator' | 'system', text: string): Promise<void>;
  send(text: string): Promise<void>;
  help(): void;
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
        await host.generate('impersonate');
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
      case 'help':
        host.help();
        break;
      default:
        throw new Error(`/${c.name} is not a command.`);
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
  if (starts.length > 1) return `More than one persona starts with "${name}": ${starts.map((p) => p.name).join(', ')}. Type more of the name.`;
  const all = personas.map((p) => p.name).join(', ');
  return `There is no persona named "${name}".${all ? ` Yours are: ${all}.` : ' Add one under Settings, Personas.'}`;
}
