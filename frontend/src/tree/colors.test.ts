import { expect, test } from 'vitest';

import { CHANGE_FOLDER_COLOR, TONE_COUNT, changeColor, folderColor, tileColor } from './colors';

function contrastWithWhite(color: string): number {
  const [hue, saturation, lightness] = color.match(/[\d.]+/g)!.map(Number);
  const s = saturation / 100;
  const l = lightness / 100;
  const channel = (n: number) => {
    const k = (n + hue / 30) % 12;
    const value = l - s * Math.min(l, 1 - l) * Math.max(-1, Math.min(k - 3, 9 - k, 1));
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  };
  const luminance = 0.2126 * channel(0) + 0.7152 * channel(8) + 0.0722 * channel(4);
  return 1.05 / (luminance + 0.05);
}

test('white text meets WCAG AA on every tile and folder colour', () => {
  for (let tone = 0; tone < TONE_COUNT; tone += 1) {
    for (const isWaiting of [false, true]) {
      const tiles = Array.from({ length: 12 }, (_, index) => tileColor(tone, index, isWaiting));
      for (const color of [folderColor(tone, isWaiting), ...tiles]) {
        expect(contrastWithWhite(color), color).toBeGreaterThanOrEqual(4.5);
      }
    }
  }
});

test('white text meets WCAG AA on every growth colour', () => {
  expect(contrastWithWhite(CHANGE_FOLDER_COLOR)).toBeGreaterThanOrEqual(4.5);
  for (let change = -40; change <= 40; change += 1) {
    expect(contrastWithWhite(changeColor(change, 1000)), `${change}`).toBeGreaterThanOrEqual(4.5);
  }
});
