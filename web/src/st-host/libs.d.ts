// SPDX-License-Identifier: AGPL-3.0-or-later

declare module 'droll' {
  const droll: {
    validate(formula: string): boolean;
    roll(formula: string): { rolls: number[]; modifier: number; total: number } | false;
  };
  export default droll;
}
