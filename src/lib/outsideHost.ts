/** H2: the host shown in the outside-link bar. The bar is about 409 px wide and
 * shows about 52 characters of host. A CSS ellipsis would cut the END off a long
 * host, which is the part that tells one host from another (the domain and its
 * top level), so a host that does not fit is shown by its end instead: a leading
 * ellipsis and the last 51 characters. A host that fits is shown unchanged. */
export const HOST_SHOWN_LENGTH = 52;

export function showHost(host: string): string {
  if (host.length <= HOST_SHOWN_LENGTH) return host;
  return `…${host.slice(host.length - (HOST_SHOWN_LENGTH - 1))}`;
}
