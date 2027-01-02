/** The names of a part's parameters as a person types them: by themselves, where the document writes `params.` before each. */

const WORD = /(?<![\w.])[a-z_]\w*(?![\w.(])/gi;

export const wordsIn = (expression: string): readonly string[] => expression.match(WORD) ?? [];

/** `= sled_length / 2` as `= params.sled_length / 2`. What starts with no `=` is a value and stays as it is. */
export function withParams(typed: string, params: readonly string[]): string {
  if (!typed.trimStart().startsWith("=")) return typed;
  const known = new Set(params);
  return typed.replace(WORD, (w) => (known.has(w) ? `params.${w}` : w));
}
