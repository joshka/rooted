/** Tile colours. White text on every one of them meets WCAG AA, which colors.test.ts checks. */

interface Tone {
  hue: number;
  saturation: number;
  lightness: number;
}

const TONES: Tone[] = [
  { hue: 258, saturation: 40, lightness: 54 },
  { hue: 217, saturation: 48, lightness: 48 },
  { hue: 187, saturation: 44, lightness: 36 },
  { hue: 145, saturation: 36, lightness: 37 },
  { hue: 22, saturation: 48, lightness: 42 },
  { hue: 338, saturation: 42, lightness: 49 },
  { hue: 220, saturation: 10, lightness: 42 },
];

export const TONE_COUNT = TONES.length;
/** The grey tone, for anything that is not part of one top-level folder. */
export const NEUTRAL_TONE = TONES.length - 1;

/** Neighbouring tiles differ slightly so their edges can be seen. */
export function tileColor(tone: number, index: number, isWaiting = false): string {
  const { hue, saturation, lightness } = shade(tone, isWaiting);
  return hsl(hue + ((index % 3) - 1) * 5, saturation, lightness - (index % 4) * 2.5);
}

/** The darker background of a folder, seen in its name band and between its tiles. */
export function folderColor(tone: number, isWaiting = false): string {
  const { hue, saturation, lightness } = shade(tone, isWaiting);
  return hsl(hue, saturation * 0.75, lightness * 0.6);
}

/** Folders a scan has not reached yet are greyer. Paler ones would leave the text hard to read. */
function shade(tone: number, isWaiting: boolean): Tone {
  const { hue, saturation, lightness } = TONES[tone];
  if (!isWaiting) return TONES[tone];
  return { hue, saturation: saturation * 0.45, lightness: Math.min(lightness, 43) };
}

/** In the Growth view: orange for growth, green for shrinkage, grey for little or no change. */
export function changeColor(change: number, folderSize: number): string {
  // A change of 3% of the folder on screen gets the strongest colour.
  const strength = Math.min(1, Math.abs(change) / Math.max(1, folderSize * 0.03));
  if (strength < 0.12) return UNCHANGED_COLOR;
  return change > 0
    ? hsl(28 - strength * 8, 30 + strength * 28, 35 + strength * 7)
    : hsl(168, 28 + strength * 16, 31 + strength * 2);
}

const UNCHANGED_COLOR = hsl(225, 8, 33);
export const CHANGE_FOLDER_COLOR = hsl(225, 9, 22);

function hsl(hue: number, saturation: number, lightness: number): string {
  return `hsl(${hue} ${saturation}% ${lightness}%)`;
}
