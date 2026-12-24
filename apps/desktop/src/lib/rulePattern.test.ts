import { describe, expect, it } from "vitest";
import { clip, patternMatchesPart, patternProblem, shortPattern } from "./rulePattern";

describe("rule patterns (same cases as domain/approval_rules.rs)", () => {
  it("matches a command, with or without a star", () => {
    expect(patternMatchesPart("git push", "git push origin main")).toBe(true);
    expect(patternMatchesPart("git push", "git push")).toBe(true);
    expect(patternMatchesPart("git push", "git pushx")).toBe(false);
    expect(patternMatchesPart("git push*", "git pushx")).toBe(true);
    expect(patternMatchesPart("npm run *", "npm run lint")).toBe(true);
    expect(patternMatchesPart("npm run *", "npx npm run lint")).toBe(false);
    expect(patternMatchesPart("*production*", "deploy --env production")).toBe(true);
    expect(patternMatchesPart("NPM CI", "npm ci")).toBe(true);
    expect(patternMatchesPart("Bash(npm ci)", "npm ci")).toBe(true);
  });

  it("matches tools and their paths", () => {
    expect(patternMatchesPart("Write", "Write src/a.ts")).toBe(true);
    expect(patternMatchesPart("Write(src/*)", "Write src/a/b.ts")).toBe(true);
    expect(patternMatchesPart("Write(src/**)", "Write docs/a.md")).toBe(false);
    expect(patternMatchesPart("Edit", "Write src/a.ts")).toBe(false);
    // A bash command named like a tool is still a command: the backend matches it too.
    expect(patternMatchesPart("write", "write a.txt")).toBe(true);
  });

  it("refuses a pattern that matches everything", () => {
    expect(patternProblem("*")).not.toBeNull();
    expect(patternProblem("Bash(*)")).not.toBeNull();
    expect(patternProblem("npm *")).toBeNull();
  });

  describe("parts AAOP cannot read", () => {
    it("match only the exact command", () => {
      const raw = "find src -exec sh -c 'cat \"$1\"' _ {} \\;";
      const text = "find src -exec sh -c cat $1 _ {} ;";
      expect(patternMatchesPart(raw, text, raw)).toBe(true);
      expect(patternMatchesPart(`Bash(${raw})`, text, raw)).toBe(true);
      expect(patternMatchesPart(raw.replace("src", "src  "), text, raw)).toBe(true);
      expect(patternMatchesPart("find *", text, raw)).toBe(false);
      expect(patternMatchesPart("find", text, raw)).toBe(false);
    });
  });

  describe("short patterns", () => {
    it("keep short ones and cut long ones with their length", () => {
      expect(shortPattern("npm run *")).toBe("npm run *");
      const long = `python3 - <<'EOF' ${"print(1) ".repeat(40)}`;
      const n = [...long.trim().split(/\s+/).join(" ")].length;
      expect(shortPattern(long, true)).toBe(
        `${long.slice(0, 50).trimEnd()}… (exact command, ${n} characters)`,
      );
      expect(clip("x".repeat(400))).toHaveLength(301);
    });
  });
});
