import { describe, expect, it } from "vitest";
import { lineDiff } from "./linediff";

describe("lineDiff", () => {
  it("marks added and removed lines around unchanged ones", () => {
    const d = lineDiff('{\n  "a": 1\n}\n', '{\n  "a": 1,\n  "b": 2\n}\n');
    expect(d).toEqual([
      { kind: "same", text: "{" },
      { kind: "del", text: '  "a": 1' },
      { kind: "add", text: '  "a": 1,' },
      { kind: "add", text: '  "b": 2' },
      { kind: "same", text: "}" },
    ]);
  });
  it("treats a missing file as empty", () => {
    expect(lineDiff(null, "{}\n")).toEqual([{ kind: "add", text: "{}" }]);
    expect(lineDiff("{}\n", null)).toEqual([{ kind: "del", text: "{}" }]);
  });
});
