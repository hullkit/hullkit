// The toy plugin in TypeScript: calls host.hello and returns a greeting from commands.run.
import { hello } from "exp:plugin/host@1.0.0";

export const commands = {
  run(): string {
    return `${hello()} (TypeScript guest)`;
  },
};
