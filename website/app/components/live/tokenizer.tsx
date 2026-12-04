import type { ReactNode } from "react";

export type Lang = "shell" | "ssh" | "json" | "toml" | "text";

export type TokenKind =
  | "kw"
  | "fn"
  | "str"
  | "num"
  | "flag"
  | "op"
  | "comment"
  | "ident"
  | "key"
  | "punct";

export interface Token {
  kind: TokenKind;
  text: string;
}

const KEYWORDS = new Set([
  "ssh", "sftp", "mosh", "docker", "systemctl", "journalctl", "tail", "cat", "ls", "cd", "grep",
  "curl", "cargo", "git", "claude", "mcp", "add", "status", "logs", "ps", "restart", "reload",
  "rm", "sudo", "chmod", "chown", "ss", "netstat", "put", "get", "mkdir", "kill", "pkill",
  "Host", "HostName", "User", "Port", "ProxyJump", "IdentityFile", "LocalForward", "DynamicForward",
  "ServerAliveInterval", "ForwardAgent", "true", "false", "null",
]);

const TOKEN_RE =
  /(#[^\n]*)|("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*')|(--?[A-Za-z0-9][\w-]*)|(\b\d+(?:\.\d+)?(?:ms|s|KiB|MiB|MB|GB|%)?\b)|(\$[A-Za-z_]\w*)|([A-Za-z_./~][\w./:~@-]*)|(\s+)|([^\sA-Za-z_0-9])/g;

function classifyIdent(text: string, lang: Lang): TokenKind {
  if (KEYWORDS.has(text)) return "kw";
  if (lang === "json" || lang === "toml") return "key";
  if (text.includes("@")) return "fn";
  if (text.startsWith("/") || text.startsWith("~")) return "str";
  return "ident";
}

export function tokenize(line: string, lang: Lang): Token[] {
  const tokens: Token[] = [];
  const re = new RegExp(TOKEN_RE.source, TOKEN_RE.flags);
  let m: RegExpExecArray | null;
  while ((m = re.exec(line)) !== null) {
    const [full, comment, str, flag, num, op, ident, space, punct] = m;
    if (comment) tokens.push({ kind: "comment", text: comment });
    else if (str) tokens.push({ kind: "str", text: str });
    else if (flag) tokens.push({ kind: "flag", text: flag });
    else if (num) tokens.push({ kind: "num", text: num });
    else if (op) tokens.push({ kind: "op", text: op });
    else if (ident) tokens.push({ kind: classifyIdent(ident, lang), text: ident });
    else if (space) tokens.push({ kind: "punct", text: space });
    else if (punct) tokens.push({ kind: "punct", text: punct });
    else tokens.push({ kind: "punct", text: full });
    if (full.length === 0) re.lastIndex++;
  }
  return tokens;
}

export const TOKEN_CLASS: Record<TokenKind, string> = {
  kw: "text-blue-700 dark:text-sky-300",
  fn: "text-violet-700 dark:text-violet-300",
  str: "text-emerald-700 dark:text-emerald-300",
  num: "text-amber-700 dark:text-amber-300",
  flag: "text-cyan-700 dark:text-cyan-300",
  op: "text-fuchsia-700 dark:text-fuchsia-300",
  comment: "italic text-slate-400 dark:text-slate-500",
  ident: "text-slate-800 dark:text-slate-200",
  key: "text-slate-700 dark:text-slate-300",
  punct: "text-slate-500 dark:text-slate-400",
};

export function highlight(code: string, lang: Lang): ReactNode {
  return code.split("\n").map((line, i) => (
    <span key={i} className="block">
      {tokenize(line, lang).map((tok, j) => (
        <span key={j} className={TOKEN_CLASS[tok.kind]}>
          {tok.text}
        </span>
      ))}
      {line.length === 0 ? " " : null}
    </span>
  ));
}
