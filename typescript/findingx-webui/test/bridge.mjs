import assert from "node:assert/strict";
import { call, command, shellQuote } from "../dist/bridge.js";
import { serializeStrategy, validateStrategy } from "../dist/strategy.js";

assert.equal(shellQuote("plain"), "'plain'");
assert.equal(shellQuote("a'b"), "'a'\\''b'");
assert.equal(command("set_conf", "findingx.conf", "O'Reilly"),
  "'sh' '/data/adb/modules/findingx_webui/webui.sh' 'set_conf' 'findingx.conf' 'O'\\''Reilly'");
assert.deepEqual(validateStrategy({ LEVEL: 5 }), ["LEVEL must be 1..4"]);
assert.equal(serializeStrategy({ PROFILE: "gaming", LEVEL: 4 }), "PROFILE=gaming\nLEVEL=4");
const response = await call({ exec: async () => "diagnostic\n{\"ok\":true,\"value\":7}\n" }, "status");
assert.equal(response.value, 7);
await assert.rejects(() => call({ exec: async () => "{\"ok\":false,\"error\":\"bad\"}" }, "status"), /bad/);
console.log("TypeScript bridge/strategy smoke tests: OK");
