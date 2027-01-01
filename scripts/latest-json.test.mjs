import { expect, test } from "vitest";
import { latest } from "./latest-json.mjs";

test("each installer goes to the systems it is for, and an old one is refused", () => {
  const found = latest(
    {
      "Agion_0.3.0_x64-setup.exe.sig": "nsis\n",
      "Agion_0.3.0_x64_en-US.msi.sig": "msi",
      "Agion_0.3.0_aarch64.app.tar.gz.sig": "mac",
      "Agion_0.3.0_x64.app.tar.gz.sig": "intel",
    },
    "v0.3.0",
    "o/agion",
  );
  expect(found.version).toBe("0.3.0");
  expect(Object.keys(found.platforms).sort()).toEqual([
    "darwin-aarch64",
    "darwin-x86_64",
    "windows-x86_64",
    "windows-x86_64-msi",
    "windows-x86_64-nsis",
  ]);
  expect(found.platforms["windows-x86_64"]).toEqual({
    signature: "nsis",
    url: "https://github.com/o/agion/releases/download/v0.3.0/Agion_0.3.0_x64-setup.exe",
  });
  // The tag moved on, the version of the app did not.
  expect(() => latest({ "Agion_0.2.0_x64-setup.exe.sig": "x" }, "v0.3.0", "o/agion")).toThrow(
    "0.3.0",
  );
});
