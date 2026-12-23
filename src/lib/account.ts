/**
 * Browsing and previews are open to guests; taking a sound out of the app
 * (drag into a DAW, download, export) and favorites need an account.
 *
 * `null` = not known yet, or the session could not be checked: the action goes
 * through and the native side, which holds the session, decides.
 */
let signedIn: boolean | null = null;
let ask: ((retry?: () => void) => void) | null = null;

export function setSignedIn(value: boolean | null) {
  signedIn = value;
}

/** Registers what opens the sign-in dialog. Returns a function that removes it. */
export function onSignInNeeded(handler: (retry?: () => void) => void) {
  ask = handler;
  return () => {
    if (ask === handler) ask = null;
  };
}

/** True when the action may run. Otherwise opens sign-in; `retry` runs once signed in. */
export function requireAccount(retry?: () => void): boolean {
  if (signedIn !== false || !ask) return true;
  ask(retry);
  return false;
}

/** A sound already on this computer needs no account: nothing is downloaded. */
export const isOnThisComputer = (item: { source?: string; localAvailable?: boolean }) =>
  !!item.localAvailable || (!!item.source && item.source !== "cloud");
