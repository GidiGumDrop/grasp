import { exec } from "node:child_process";

export function pack(name: string) {
  exec(`tar cf out.tar ${name}`);
}
