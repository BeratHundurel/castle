.PHONY: start start-agent check mcp-development-build

start:
	watchexec -e rs -r cargo run

# The child environment overrides .env without modifying developer settings.
start-agent:
	pwsh -NoProfile -Command "& { $$env:DATABASE_URL = 'sqlite:' + [System.IO.Path]::GetFullPath('.agent-data/castle.db').Replace('\', '/'); watchexec -e rs -r cargo run; exit $$LASTEXITCODE }"

check:
	cargo fmt --all --check
	cargo lint
	cargo t --package test_support --test architecture

# Builds the MCP helper for both the debug app and the agent launcher.
mcp-development-build:
	pwsh -NoProfile -File .\scripts\mcp\build.ps1
