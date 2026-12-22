import { send } from "./mail";

export async function welcome(user: string) {
  send(user);
}
