export function shellQuote(value) {
    return `'${value.replaceAll("'", "'\\''")}'`;
}
export function command(action, ...args) {
    return ["sh", "/data/adb/modules/findingx_webui/webui.sh", action, ...args]
        .map(shellQuote)
        .join(" ");
}
export async function call(bridge, action, ...args) {
    const raw = await bridge.exec(command(action, ...args));
    const lines = String(raw ?? "").trim().split(/\r?\n/).filter(Boolean);
    for (let index = lines.length - 1; index >= 0; index -= 1) {
        try {
            const line = lines[index];
            if (line === undefined)
                continue;
            const response = JSON.parse(line);
            if (!response.ok)
                throw new Error(response.error || "backend request failed");
            return response;
        }
        catch (error) {
            if (!(error instanceof SyntaxError))
                throw error;
        }
    }
    throw new Error("backend returned no valid JSON");
}
