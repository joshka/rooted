export interface Session {
  sign_in_required: boolean;
  signed_in: boolean;
}

/** Whether the server requires signing in. Errors count as no, since this only decides on a button. */
export async function getSession(): Promise<Session> {
  try {
    const response = await fetch('/auth/session');
    if (response.ok) return (await response.json()) as Session;
  } catch {
    // The page's own requests report a server that is down.
  }
  return { sign_in_required: false, signed_in: false };
}

/** Where to go when an answer says that the session has ended, or null when it has not. */
export function signInUrl(response: Response, page: Location): string | null {
  if (response.status !== 401) return null;
  const next = `${page.pathname}${page.search}${page.hash}`;
  return `/auth/sign-in?next=${encodeURIComponent(next)}`;
}

/** Fetch from the API, going to the sign-in page if the session has ended. */
export async function fetchSignedIn(input: string, init?: RequestInit): Promise<Response> {
  const response = await fetch(input, init);
  const url = signInUrl(response, window.location);
  if (url) window.location.assign(url);
  return response;
}
