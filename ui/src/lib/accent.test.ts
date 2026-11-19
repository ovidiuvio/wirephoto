import { describe, expect, it } from 'vitest';
import { accentRgb, deriveAccent } from './accent';

describe('deriveAccent (lith src/ui/accent.js)', () => {
  it('derives Sage as lith does', () => {
    const t = deriveAccent(accentRgb('sage'));
    expect(t['--accent-rgb']).toBe('96, 186, 168');
    // hover: mixed with white .22; deep: with black .32; track: #2c2c2e with the accent .07
    expect(t['--accent-hover-rgb']).toBe('131, 201, 187');
    expect(t['--accent-deep']).toBe('#417e72');
    expect(t['--slider-track']).toBe('#303637');
  });

  it('puts the better-contrasting ink on the accent', () => {
    expect(deriveAccent(accentRgb('azure'))['--on-accent']).toBe('#01101f');
    expect(deriveAccent([20, 40, 120])['--on-accent']).toBe('#ffffff');
  });

  it('takes a custom colour, and falls back to Sage', () => {
    expect(accentRgb('#ff0000')).toEqual([255, 0, 0]);
    expect(accentRgb('nonsense')).toEqual([96, 186, 168]);
  });
});
