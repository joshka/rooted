import { describe, expect, it } from 'vitest';
import { signInUrl } from './session';

describe('signInUrl', () => {
  const page = new URL('http://rooted.test/path?path=/scan/a%26b#top') as unknown as Location;

  it('returns to the same page after the session ends', () => {
    const url = signInUrl(new Response('', { status: 401 }), page);
    const next = new URL(url!, page.href).searchParams.get('next');
    expect(next).toBe('/path?path=/scan/a%26b#top');
  });

  it('leaves other answers alone', () => {
    expect(signInUrl(new Response('', { status: 200 }), page)).toBeNull();
    expect(signInUrl(new Response('', { status: 403 }), page)).toBeNull();
  });
});
