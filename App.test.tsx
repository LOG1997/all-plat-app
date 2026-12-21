// The Rust root tested from TypeScript: `nsh test` runs this file in a
// headless runner it builds with the crate, and `open(".")` starts the root
// (`nsh.json` "root").
import { expect, open, test } from "nsh/test";

test("shows the device manager", async () => {
  const app = await open(".");
  expect(app.texts()).toContain("WOL 设备管理");
  expect(app.texts()).toContain("添加");
});

test("opens the add sheet and adds a device through the UI", async () => {
  const app = await open(".");
  await app.press("添加");

  // Type into the fields by their placeholders.
  await app.type("text:NAS / 客厅电脑", "测试NAS");
  await app.type("text:aa:bb:cc:dd:ee:ff", "00:11:22:33:44:55");
  await app.type("text:192.168.1.255 或 192.168.1.10/24", "192.168.1.255");

  await app.press("保存");

  // The device now appears in the list.
  const texts = app.texts();
  expect(texts).toContain("测试NAS");
  expect(texts).toContain("MAC  00:11:22:33:44:55");
  expect(texts).not.toContain("唤醒");
  expect(texts).not.toContain("探测");

  await app.press("测试NAS");
  const actionTexts = app.texts();
  expect(actionTexts).toContain("唤醒");
  expect(actionTexts).toContain("探测");
  expect(actionTexts).toContain("编辑");
  expect(actionTexts).toContain("删除");

  await app.press("探测");
  await app.wait(100);
  expect(app.texts()).toContain("测试NAS (未知)");

  await app.press("唤醒");
  await app.wait(100);
  expect(app.texts()).toContain("已发送唤醒包到 192.168.1.255（102 字节）");
});
