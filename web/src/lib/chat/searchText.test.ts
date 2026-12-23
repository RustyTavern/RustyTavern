// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { highlightTerms, marks } from './searchText';

describe('highlightTerms', () => {
  it('keeps phrases and words, drops excluded words', () => {
    expect(highlightTerms('"red door" dragon -cat')).toEqual(['red door', 'dragon']);
  });
});

describe('marks', () => {
  const hits = (text: string, terms: string[]) => marks(text, terms).filter((p) => p.hit).map((p) => p.text);
  it('matches word prefixes, any case', () => {
    expect(hits('The Dragons sleep; a snapdragon wakes.', ['drag'])).toEqual(['Drag']);
  });
  it('marks Chinese, Japanese and Korean words anywhere', () => {
    expect(hits('巨大な竜が眠る', ['竜'])).toEqual(['竜']);
    expect(hits('오래된성에서', ['성'])).toEqual(['성']);
  });
  it('keeps the whole text in order', () => {
    expect(marks('a red door', ['red door']).map((p) => p.text).join('')).toBe('a red door');
  });
  it('handles text with no terms', () => {
    expect(marks('plain', [])).toEqual([{ text: 'plain', hit: false }]);
  });
});
