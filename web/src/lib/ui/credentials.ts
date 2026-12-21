// SPDX-License-Identifier: AGPL-3.0-or-later
// Password managers treat any password-looking field, or a form that goes away
// after a submit, as a login to save. Only the sign-in and account password
// fields are credentials; everything else is told to stay out.

const IGNORE: Record<string, string> = {
  autocomplete: 'off',
  'data-1p-ignore': 'true',
  'data-lpignore': 'true',
  'data-bwignore': 'true',
  'data-form-type': 'other',
};

const FIELDS = 'input, textarea, select, form';

/** Fields that really are credentials carry `data-credential` and are left alone. */
export function isCredential(el: Element): boolean {
  return el.closest('[data-credential]') !== null;
}

export function guard(el: Element): void {
  if (isCredential(el)) return;
  const tag = el.tagName;
  if (tag === 'INPUT') {
    const type = (el as HTMLInputElement).type;
    if (type === 'file' || type === 'checkbox' || type === 'radio' || type === 'range' || type === 'button' || type === 'submit') return;
  }
  for (const [k, v] of Object.entries(IGNORE)) {
    // A field that chose its own autocomplete (a username hint, say) keeps it.
    if (k === 'autocomplete' && el.hasAttribute(k)) continue;
    if (el.getAttribute(k) !== v) el.setAttribute(k, v);
  }
}

export function guardTree(root: ParentNode): void {
  if (root instanceof Element && root.matches(FIELDS)) guard(root);
  root.querySelectorAll(FIELDS).forEach(guard);
}

/** Guards what is on the page now and every field added later. */
export function watchCredentials(root: HTMLElement): () => void {
  guardTree(root);
  const mo = new MutationObserver((records) => {
    for (const r of records) r.addedNodes.forEach((n) => n instanceof Element && guardTree(n));
  });
  mo.observe(root, { childList: true, subtree: true });
  return () => mo.disconnect();
}
