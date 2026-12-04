import { ImageResponse } from "next/og";
import { readFile } from "node:fs/promises";
import { join } from "node:path";

// fixme: placeholder copy
export const alt = "testingterm — a terminal for agents to test terminal apps";
export const size = { width: 1200, height: 630 };
export const contentType = "image/png";

export default async function Image() {
  const [regular, medium, shot] = await Promise.all([
    readFile(join(process.cwd(), "assets/JetBrainsMono-Regular.ttf")),
    readFile(join(process.cwd(), "assets/JetBrainsMono-Medium.ttf")),
    readFile(join(process.cwd(), "assets/og-terminal.png")),
  ]);
  const src = `data:image/png;base64,${shot.toString("base64")}`;

  return new ImageResponse(
    (
      <div
        style={{
          width: "100%",
          height: "100%",
          display: "flex",
          flexDirection: "column",
          backgroundColor: "#0c0c0d",
          padding: "56px 64px",
          fontFamily: "JetBrains Mono",
          color: "#ededf0",
        }}
      >
        <div style={{ display: "flex", alignItems: "center", fontSize: 40, fontWeight: 500, lineHeight: 1.2, height: 50 }}>
          testingterm
          <div style={{ width: 20, height: 40, marginLeft: 12, backgroundColor: "#39c5cf", display: "flex" }} />
        </div>
        {/* fixme: placeholder copy */}
        <div style={{ marginTop: 12, fontSize: 24, lineHeight: 1.3, color: "#82828c", display: "flex" }}>a terminal for agents to test terminal apps</div>
        <div
          style={{
            marginTop: 36,
            display: "flex",
            border: "1px solid #26262a",
            borderRadius: 10,
            overflow: "hidden",
          }}
        >
          <img src={src} width={1072} height={420} alt="" style={{ objectFit: "cover", objectPosition: "top left" }} />
        </div>
      </div>
    ),
    {
      ...size,
      fonts: [
        { name: "JetBrains Mono", data: regular, weight: 400 },
        { name: "JetBrains Mono", data: medium, weight: 500 },
      ],
    },
  );
}
