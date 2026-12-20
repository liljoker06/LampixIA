/**
 * One namespace of UI messages, in the three languages. English is the source:
 * French and Spanish must have exactly the same keys (the compiler checks it).
 *
 * - `{name}` placeholders are filled by `t(key, { name })`; numbers are
 *   formatted for the current language.
 * - Plurals: write `foo_one` and `foo_other`, then call `tn("ns.foo", count)`;
 *   `{count}` is filled in for you.
 */
export type Translation<T> = { readonly [K in keyof T]: string };

export interface Messages<T extends Record<string, string>> {
  en: T;
  fr: Translation<T>;
  es: Translation<T>;
}

export function defineMessages<T extends Record<string, string>>(messages: Messages<T>): Messages<T> {
  return messages;
}
