.PHONY: bootstrap bootstrap-full mcp-development-build mcp-agent-build check check-package test-package test test-mcp test-full test-perf start start-agent

bootstrap:
	pwsh -NoProfile -ExecutionPolicy Bypass -File .\scripts\bootstrap.ps1 -SkipWorkspaceCheck

bootstrap-full:
	pwsh -NoProfile -ExecutionPolicy Bypass -File .\scripts\bootstrap.ps1

# Build the helper beside the debug app; data is selected by the app's MCP setup.
mcp-development-build:
	pwsh -NoProfile -File .\scripts\mcp\build.ps1

# Same compiled helper; the agent launcher selects an isolated database.
mcp-agent-build: mcp-development-build

check:
	pwsh -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify.ps1 -Lane Fast

check-package:
	pwsh -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify.ps1 -Lane Package -Package "$(PACKAGE)"

# Batch package tests; optionally narrow by test name/target or include doctests.
test-package:
	pwsh -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify.ps1 -Lane Tests -Package "$(PACKAGE)" $(if $(TEST),-TestFilter "$(TEST)",) $(if $(TEST_TARGET),-TestTarget "$(TEST_TARGET)",) $(if $(filter 1 true yes,$(DOCS)),-Doc,)

test:
	pwsh -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify.ps1 -Lane NonUi

test-mcp:
	pwsh -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify.ps1 -Lane Mcp

test-full:
	pwsh -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify.ps1 -Lane Workspace

# Run one exact Rust performance test. Set IGNORED=1 for a #[ignore] baseline probe.
test-perf:
	pwsh -NoProfile -ExecutionPolicy Bypass -File .\scripts\verify.ps1 -Lane Performance -Package "$(PACKAGE)" -TestFilter "$(TEST)" $(if $(TEST_TARGET),-TestTarget "$(TEST_TARGET)",) $(if $(filter 1 true yes,$(IGNORED)),-IncludeIgnored,)

start:
	watchexec -e rs -r cargo run

# The child environment overrides .env without modifying developer settings.
start-agent:
	pwsh -NoProfile -Command "& { $$env:DATABASE_URL = 'sqlite:' + [System.IO.Path]::GetFullPath('.agent-data/castle.db').Replace('\', '/'); watchexec -e rs -r cargo run; exit $$LASTEXITCODE }"
