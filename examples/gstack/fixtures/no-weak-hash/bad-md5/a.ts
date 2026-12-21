import crypto from 'crypto';
export function hash(s: string): string {
  return crypto.createHash('md5').update(s).digest('hex');
}
