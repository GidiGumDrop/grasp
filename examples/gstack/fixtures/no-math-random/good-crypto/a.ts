import crypto from 'crypto';
export function token(): string {
  return crypto.randomUUID();
}
