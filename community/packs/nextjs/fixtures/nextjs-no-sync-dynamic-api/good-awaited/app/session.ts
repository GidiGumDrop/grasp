import { cookies, headers } from "next/headers";

export async function loadSession() {
  const store = await cookies();
  const h = await headers();
  return [store.get("session"), h.get("x-request-id")];
}
