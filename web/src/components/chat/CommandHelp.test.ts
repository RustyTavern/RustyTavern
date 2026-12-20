// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import { render } from '@testing-library/svelte';
import { describe, expect, it } from 'vitest';
import { COMMANDS } from '../../lib/chat/commands';
import CommandHelp from './CommandHelp.svelte';

describe('slash command help', () => {
  it('keeps a space between a command and its other names', () => {
    const { container } = render(CommandHelp, { onclose: () => undefined });
    const terms = [...container.querySelectorAll('dt')];
    expect(terms).toHaveLength(COMMANDS.length);
    COMMANDS.forEach((c, i) => {
      const line = terms[i]!.textContent!.replace(/\s+/g, ' ').trim();
      expect(line).toBe([c.usage, ...c.aliases.map((a) => `or /${a}`)].join(' '));
      // Each other name is its own element, spaced by CSS as well.
      expect(terms[i]!.querySelectorAll('.alias')).toHaveLength(c.aliases.length);
    });
    expect(COMMANDS.some((c) => c.aliases.length > 0)).toBe(true);
  });
});
