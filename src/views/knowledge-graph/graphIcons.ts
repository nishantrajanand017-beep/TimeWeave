import type { GraphNode, GraphNodeKind } from "../../contracts/records";

export type AppGlyph =
  | "chrome"
  | "vscode"
  | "explorer"
  | "terminal"
  | "edge"
  | "firefox"
  | "git"
  | "editor"
  | "chat"
  | "dtm"
  | "generic_app";

/** Map known executable names (`app_id`) to recognizable application glyphs. */
export function resolveAppGlyph(appId: string | null): AppGlyph {
  if (!appId) return "generic_app";
  const k = appId.toLowerCase();
  if (k.includes("chrome") || k.includes("chromium")) return "chrome";
  if (k === "code.exe" || k.startsWith("code ") || k.includes("vscode") || k.includes("cursor"))
    return "vscode";
  if (k === "explorer.exe") return "explorer";
  if (
    k === "windowsterminal.exe" ||
    k === "wt.exe" ||
    k === "powershell.exe" ||
    k === "pwsh.exe" ||
    k === "cmd.exe" ||
    k.includes("terminal")
  )
    return "terminal";
  if (k.includes("msedge")) return "edge";
  if (k.includes("firefox")) return "firefox";
  if (k.includes("git") || k.includes("github")) return "git";
  if (k.includes("notepad") || k.includes("sublime") || k.includes("obsidian")) return "editor";
  if (k.includes("slack") || k.includes("discord") || k.includes("teams")) return "chat";
  if (k.includes("digital-time-machine")) return "dtm";
  return "generic_app";
}

function drawChromeGlyph(ctx: CanvasRenderingContext2D, r: number): void {
  // Recognizable tri-spoke ring + inner lens.
  ctx.lineWidth = Math.max(1.3, r * 0.16);
  ctx.strokeStyle = "#ffffff";
  ctx.beginPath();
  ctx.arc(0, 0, r * 0.72, 0, Math.PI * 2);
  ctx.stroke();

  ctx.fillStyle = "#ffffff";
  ctx.beginPath();
  ctx.arc(0, 0, r * 0.28, 0, Math.PI * 2);
  ctx.fill();

  for (const ang of [-Math.PI / 6, Math.PI / 2, (Math.PI * 7) / 6]) {
    ctx.beginPath();
    ctx.moveTo(Math.cos(ang) * r * 0.28, Math.sin(ang) * r * 0.28);
    ctx.lineTo(Math.cos(ang) * r * 0.72, Math.sin(ang) * r * 0.72);
    ctx.stroke();
  }
}

function drawVsCodeGlyph(ctx: CanvasRenderingContext2D, r: number): void {
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = Math.max(1.5, r * 0.18);
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  // Distinct ribbon / code fold.
  ctx.beginPath();
  ctx.moveTo(-r * 0.55, -r * 0.32);
  ctx.lineTo(r * 0.42, r * 0.52);
  ctx.lineTo(r * 0.42, -r * 0.52);
  ctx.lineTo(-r * 0.55, r * 0.32);
  ctx.stroke();
}

function drawExplorerGlyph(ctx: CanvasRenderingContext2D, r: number): void {
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = Math.max(1.3, r * 0.16);
  ctx.lineJoin = "round";
  ctx.beginPath();
  ctx.moveTo(-r * 0.65, -r * 0.42);
  ctx.lineTo(-r * 0.15, -r * 0.42);
  ctx.lineTo(0, -r * 0.22);
  ctx.lineTo(r * 0.65, -r * 0.22);
  ctx.lineTo(r * 0.65, r * 0.48);
  ctx.lineTo(-r * 0.65, r * 0.48);
  ctx.closePath();
  ctx.stroke();
}

function drawTerminalGlyph(ctx: CanvasRenderingContext2D, r: number): void {
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = Math.max(1.4, r * 0.17);
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  ctx.beginPath();
  ctx.moveTo(-r * 0.52, -r * 0.35);
  ctx.lineTo(-r * 0.1, 0);
  ctx.lineTo(-r * 0.52, r * 0.35);
  ctx.moveTo(r * 0.05, r * 0.35);
  ctx.lineTo(r * 0.55, r * 0.35);
  ctx.stroke();
}

function drawGlobeGlyph(ctx: CanvasRenderingContext2D, r: number): void {
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = Math.max(1.2, r * 0.15);
  ctx.beginPath();
  ctx.arc(0, 0, r * 0.65, 0, Math.PI * 2);
  ctx.moveTo(-r * 0.65, 0);
  ctx.lineTo(r * 0.65, 0);
  ctx.stroke();
  ctx.beginPath();
  ctx.ellipse(0, 0, r * 0.32, r * 0.65, 0, 0, Math.PI * 2);
  ctx.stroke();
}

function drawGitGlyph(ctx: CanvasRenderingContext2D, r: number): void {
  ctx.strokeStyle = "#ffffff";
  ctx.fillStyle = "#ffffff";
  ctx.lineWidth = Math.max(1.3, r * 0.16);
  ctx.beginPath();
  ctx.moveTo(-r * 0.35, -r * 0.45);
  ctx.lineTo(-r * 0.35, r * 0.45);
  ctx.moveTo(-r * 0.35, 0);
  ctx.quadraticCurveTo(r * 0.15, 0, r * 0.35, -r * 0.32);
  ctx.stroke();
  for (const [cx, cy] of [
    [-r * 0.35, -r * 0.45],
    [-r * 0.35, r * 0.45],
    [r * 0.35, -r * 0.32],
  ] as const) {
    ctx.beginPath();
    ctx.arc(cx, cy, r * 0.14, 0, Math.PI * 2);
    ctx.fill();
  }
}

function drawGenericAppGlyph(ctx: CanvasRenderingContext2D, r: number): void {
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = Math.max(1.3, r * 0.15);
  ctx.strokeRect(-r * 0.56, -r * 0.44, r * 1.12, r * 0.88);
  ctx.beginPath();
  ctx.moveTo(-r * 0.56, -r * 0.16);
  ctx.lineTo(r * 0.56, -r * 0.16);
  ctx.stroke();
}

function drawFileGlyph(ctx: CanvasRenderingContext2D, r: number): void {
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = Math.max(1.2, r * 0.15);
  ctx.lineJoin = "round";
  ctx.beginPath();
  ctx.moveTo(-r * 0.45, -r * 0.58);
  ctx.lineTo(r * 0.15, -r * 0.58);
  ctx.lineTo(r * 0.45, -r * 0.25);
  ctx.lineTo(r * 0.45, r * 0.58);
  ctx.lineTo(-r * 0.45, r * 0.58);
  ctx.closePath();
  ctx.stroke();
}

function drawSearchGlyph(ctx: CanvasRenderingContext2D, r: number): void {
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = Math.max(1.4, r * 0.17);
  ctx.lineCap = "round";
  ctx.beginPath();
  ctx.arc(-r * 0.12, -r * 0.12, r * 0.42, 0, Math.PI * 2);
  ctx.moveTo(r * 0.18, r * 0.18);
  ctx.lineTo(r * 0.55, r * 0.55);
  ctx.stroke();
}

function drawClockGlyph(ctx: CanvasRenderingContext2D, r: number): void {
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = Math.max(1.3, r * 0.15);
  ctx.lineCap = "round";
  ctx.beginPath();
  ctx.arc(0, 0, r * 0.6, 0, Math.PI * 2);
  ctx.moveTo(0, -r * 0.35);
  ctx.lineTo(0, 0);
  ctx.lineTo(r * 0.28, r * 0.18);
  ctx.stroke();
}

function drawPageGlyph(ctx: CanvasRenderingContext2D, r: number): void {
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = Math.max(1.2, r * 0.16);
  ctx.lineCap = "round";
  ctx.beginPath();
  ctx.moveTo(-r * 0.45, -r * 0.2);
  ctx.lineTo(r * 0.45, -r * 0.2);
  ctx.moveTo(-r * 0.45, r * 0.2);
  ctx.lineTo(r * 0.2, r * 0.2);
  ctx.stroke();
}

function drawAppGlyph(ctx: CanvasRenderingContext2D, glyph: AppGlyph, r: number): void {
  switch (glyph) {
    case "chrome":
      drawChromeGlyph(ctx, r);
      return;
    case "vscode":
      drawVsCodeGlyph(ctx, r);
      return;
    case "explorer":
      drawExplorerGlyph(ctx, r);
      return;
    case "terminal":
      drawTerminalGlyph(ctx, r);
      return;
    case "edge":
    case "firefox":
      drawGlobeGlyph(ctx, r);
      return;
    case "git":
      drawGitGlyph(ctx, r);
      return;
    case "editor":
      drawFileGlyph(ctx, r);
      return;
    case "dtm":
      drawClockGlyph(ctx, r);
      return;
    case "chat":
    case "generic_app":
      drawGenericAppGlyph(ctx, r);
      return;
  }
}

/** Draw the appropriate vector icon centered at `(x, y)` inside a node. */
export function drawNodeIcon(
  ctx: CanvasRenderingContext2D,
  node: GraphNode,
  x: number,
  y: number,
  radius: number,
): void {
  ctx.save();
  ctx.translate(x, y);
  const r = radius * 0.68;
  switch (node.kind) {
    case "application":
      drawAppGlyph(ctx, resolveAppGlyph(node.app_id), r);
      break;
    case "project":
      drawGitGlyph(ctx, r);
      break;
    case "website":
      drawGlobeGlyph(ctx, r);
      break;
    case "page":
      drawPageGlyph(ctx, r);
      break;
    case "search":
      drawSearchGlyph(ctx, r);
      break;
    case "folder":
      drawExplorerGlyph(ctx, r);
      break;
    case "file":
      drawFileGlyph(ctx, r);
      break;
    case "session":
      drawClockGlyph(ctx, r);
      break;
    case "activity":
      drawPageGlyph(ctx, r * 0.9);
      break;
  }
  ctx.restore();
}

export function categoryBadgeText(kind: GraphNodeKind): string {
  switch (kind) {
    case "application":
      return "APP";
    case "project":
      return "PRJ";
    case "website":
      return "WEB";
    case "page":
      return "PAGE";
    case "search":
      return "SRCH";
    case "folder":
      return "DIR";
    case "file":
      return "FILE";
    case "session":
      return "SESS";
    case "activity":
      return "ACT";
  }
}
