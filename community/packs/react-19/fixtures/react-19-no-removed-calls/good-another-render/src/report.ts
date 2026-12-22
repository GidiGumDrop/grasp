import { render } from "./template";

export function report(rows: string[]) {
  return render("report", rows);
}
