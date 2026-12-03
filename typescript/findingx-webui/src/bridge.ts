export type BackendAction =
  | "status"
  | "all"
  | "read_main"
  | "save_main"
  | "save_sf"
  | "set_conf"
  | "param_set_many"
  | "log"
  | "scene_override";

export interface BackendResponse<T = unknown> {
  ok: boolean;
  error?: string;
  value?: T;
  [key: string]: unknown;
}

export interface ExecBridge {
  exec(command: string): Promise<unknown>;
}

export function shellQuote(value: string): string {
  return `'${value.replaceAll("'", "'\\''")}'`;
}

export function command(action: BackendAction, ...args: string[]): string {
  return ["sh", "/data/adb/modules/findingx_webui/webui.sh", action, ...args]
    .map(shellQuote)
    .join(" ");
}

export async function call<T = unknown>(
  bridge: ExecBridge,
  action: BackendAction,
  ...args: string[]
): Promise<BackendResponse<T>> {
  const raw = await bridge.exec(command(action, ...args));
  const lines = String(raw ?? "").trim().split(/\r?\n/).filter(Boolean);
  for (let index = lines.length - 1; index >= 0; index -= 1) {
    try {
      const line = lines[index];
      if (line === undefined) continue;
      const response = JSON.parse(line) as BackendResponse<T>;
      if (!response.ok) throw new Error(response.error || "backend request failed");
      return response;
    } catch (error) {
      if (!(error instanceof SyntaxError)) throw error;
    }
  }
  throw new Error("backend returned no valid JSON");
}
