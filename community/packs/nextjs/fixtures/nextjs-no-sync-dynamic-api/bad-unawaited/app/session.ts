import { cookies } from "next/headers";

export async function loadSession() {
  return cookies().get("session");
}
