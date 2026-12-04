/* eslint-disable @next/next/no-img-element */
import { ImageResponse } from "next/og";
import { readFile } from "node:fs/promises";
import { join } from "node:path";

export const OG_SIZE = {
  width: 1200,
  height: 630,
} as const;

export const OG_ALT =
  "Portus — Native GPU-accelerated Rust & GPUI terminal, SSH, SFTP and MCP client";

let cachedAssets: Promise<{ logoDataUrl: string; screenshotDataUrl: string }> | null =
  null;

function loadAssets() {
  if (!cachedAssets) {
    cachedAssets = (async () => {
      const publicDir = join(process.cwd(), "public");
      const [logoBuf, screenshotBuf] = await Promise.all([
        readFile(join(publicDir, "images/logo.png")),
        readFile(join(publicDir, "images/screenshots/terminal-dark.png")),
      ]);
      return {
        logoDataUrl: `data:image/png;base64,${logoBuf.toString("base64")}`,
        screenshotDataUrl: `data:image/png;base64,${screenshotBuf.toString("base64")}`,
      };
    })();
  }
  return cachedAssets;
}

export async function renderPortusOgImage() {
  const { logoDataUrl, screenshotDataUrl } = await loadAssets();

  return new ImageResponse(
    (
      <div
        style={{
          width: "100%",
          height: "100%",
          display: "flex",
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
          padding: "52px 56px",
          backgroundColor: "#07090e",
          backgroundImage:
            "radial-gradient(circle at 82% 18%, rgba(14, 165, 233, 0.24), transparent 52%), radial-gradient(circle at 12% 90%, rgba(56, 189, 248, 0.14), transparent 46%)",
          color: "#f8fafc",
          fontFamily: "system-ui, -apple-system, BlinkMacSystemFont, sans-serif",
        }}
      >
        {/* Left: Brand & Value Prop */}
        <div
          style={{
            display: "flex",
            flexDirection: "column",
            width: 520,
            height: "100%",
            justifyContent: "space-between",
          }}
        >
          {/* Header Row */}
          <div style={{ display: "flex", alignItems: "center", gap: 16 }}>
            <img
              src={logoDataUrl}
              alt="Portus"
              width={52}
              height={52}
              style={{
                borderRadius: 12,
                border: "1px solid rgba(255,255,255,0.14)",
              }}
            />
            <span
              style={{
                fontSize: 34,
                fontWeight: 700,
                letterSpacing: "-0.02em",
                color: "#ffffff",
              }}
            >
              Portus
            </span>
            <div
              style={{
                display: "flex",
                alignItems: "center",
                marginLeft: 6,
                padding: "5px 12px",
                borderRadius: 999,
                fontSize: 13,
                fontWeight: 600,
                letterSpacing: "0.06em",
                color: "#38bdf8",
                backgroundColor: "rgba(56, 189, 248, 0.12)",
                border: "1px solid rgba(56, 189, 248, 0.3)",
              }}
            >
              RUST · GPUI · MIT
            </div>
          </div>

          {/* Main Copy */}
          <div style={{ display: "flex", flexDirection: "column", gap: 18 }}>
            <div
              style={{
                display: "flex",
                flexDirection: "column",
                fontSize: 48,
                fontWeight: 700,
                lineHeight: 1.12,
                letterSpacing: "-0.03em",
                color: "#ffffff",
              }}
            >
              <span>Native SSH, SFTP &amp;</span>
              <span>Terminal Workbench</span>
            </div>
            <div
              style={{
                fontSize: 20,
                lineHeight: 1.45,
                color: "#94a3b8",
              }}
            >
              GPU-accelerated desktop client with port forwarding, Mosh/Serial,
              and a built-in local MCP server.
            </div>
          </div>

          {/* Key Metrics */}
          <div style={{ display: "flex", gap: 12 }}>
            {[
              { value: "~4 MB", label: "Installer" },
              { value: "43.7 MB", label: "macOS RAM" },
              { value: "stdio MCP", label: "AI Agent Ready" },
            ].map((item) => (
              <div
                key={item.label}
                style={{
                  display: "flex",
                  flexDirection: "column",
                  flex: 1,
                  padding: "12px 14px",
                  borderRadius: 12,
                  backgroundColor: "rgba(255, 255, 255, 0.04)",
                  border: "1px solid rgba(255, 255, 255, 0.1)",
                }}
              >
                <span
                  style={{
                    fontSize: 21,
                    fontWeight: 700,
                    color: "#f8fafc",
                    letterSpacing: "-0.02em",
                  }}
                >
                  {item.value}
                </span>
                <span
                  style={{
                    fontSize: 13,
                    color: "#94a3b8",
                    marginTop: 4,
                  }}
                >
                  {item.label}
                </span>
              </div>
            ))}
          </div>

          {/* Footer line */}
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              fontSize: 15,
              color: "#64748b",
            }}
          >
            <span>macOS · Windows · Linux</span>
            <span style={{ color: "#38bdf8" }}>portus.fastvibe.dev</span>
          </div>
        </div>

        {/* Right: Real App Screenshot */}
        <div
          style={{
            display: "flex",
            flexDirection: "column",
            width: 530,
            gap: 16,
            alignItems: "center",
          }}
        >
          <div
            style={{
              display: "flex",
              width: 530,
              height: 336,
              borderRadius: 16,
              overflow: "hidden",
              border: "1px solid rgba(255, 255, 255, 0.16)",
              boxShadow: "0 24px 64px rgba(0, 0, 0, 0.65)",
              backgroundColor: "#0c111b",
            }}
          >
            <img
              src={screenshotDataUrl}
              alt="Portus Terminal and SFTP Screenshot"
              width={530}
              height={336}
              style={{
                width: "100%",
                height: "100%",
                objectFit: "cover",
              }}
            />
          </div>

          <div
            style={{
              display: "flex",
              flexWrap: "wrap",
              justifyContent: "center",
              gap: 10,
            }}
          >
            {["SSH & ProxyJump", "SFTP Drawer", "SOCKS5 Tunnel", "Docker Logs"].map(
              (chip) => (
                <div
                  key={chip}
                  style={{
                    display: "flex",
                    padding: "6px 12px",
                    borderRadius: 8,
                    fontSize: 13,
                    color: "#cbd5e1",
                    backgroundColor: "rgba(255, 255, 255, 0.05)",
                    border: "1px solid rgba(255, 255, 255, 0.09)",
                  }}
                >
                  {chip}
                </div>
              ),
            )}
          </div>
        </div>
      </div>
    ),
    {
      ...OG_SIZE,
    },
  );
}
