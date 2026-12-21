import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

test("workspace save confirmations advance once through workspace, global edit, and high-risk gates", async () => {
  const source = await readFile(new URL("../src/components/workspace/WorkspaceSettings.vue", import.meta.url), "utf8");

  assert.match(source, /confirmedWorkspaceEnable\.value = true/);
  assert.match(source, /confirmedGlobalEdit\.value = true/);
  assert.match(source, /confirmedHighRiskWrites\.value = true/);
  assert.match(source, /enablingWorkspace\.value && !confirmedWorkspaceEnable\.value/);
  assert.match(source, /enablingGlobalEdit\.value && !confirmedGlobalEdit\.value/);
  assert.match(source, /enablingHighRiskWrites\.value && !confirmedHighRiskWrites\.value/);
  assert.match(source, /function requestSave\(\)[\s\S]*?confirmedWorkspaceEnable\.value = false[\s\S]*?advanceConfirmations\(\)/);
  assert.doesNotMatch(source, /kind !== "workspace"|kind !== "global-edit"|kind !== "high-risk"/);
});
