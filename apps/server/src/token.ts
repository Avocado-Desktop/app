/**
 * Opaque strings handed to the client in `params` and `continuation`. YouTube uses base64 protobuf;
 * base64url JSON does the same job here. The client must send them back untouched, never read them.
 */
export const encodeToken = (value: object): string => Buffer.from(JSON.stringify(value)).toString('base64url');

export function decodeToken<T extends object>(token: string | undefined): Partial<T> | undefined {
  if (!token) return undefined;
  try {
    const value: unknown = JSON.parse(Buffer.from(token, 'base64url').toString());
    return value && typeof value === 'object' ? (value as Partial<T>) : undefined;
  } catch {
    return undefined;
  }
}
