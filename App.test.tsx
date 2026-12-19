// The Rust root tested from TypeScript: `nsh test` runs this file in a
// headless runner it builds with the crate, and `open(".")` starts the root
// (`nsh.json` "root").
import { expect, open, test } from "nsh/test";

test("shows the device manager", async () => {
  const app = await open(".");
  expect(app.texts()).toContain("WOL 设备管理");
  // The add button is present.
  expect(app.texts()).toContain("添加");
});
