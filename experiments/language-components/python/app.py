"""The toy plugin in Python: calls host.hello and returns a greeting from commands.run."""

from wit_world import exports
from wit_world.imports import host


class Commands(exports.Commands):
    def run(self) -> str:
        return f"{host.hello()} (Python guest)"
