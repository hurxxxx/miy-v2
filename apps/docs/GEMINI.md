@AGENTS.md

For an explicit cross-app request, use [miy-api-provider](.agents/skills/miy-api-provider/SKILL.md) to share an endpoint, or [miy-api-consumer](.agents/skills/miy-api-consumer/SKILL.md) to call one. Ordinary apps need no integration setup.

Use the project `miy_app` MCP entry in `.gemini/settings.json`. Before CLI work,
read [.agents/skills/miy-cli/SKILL.md](.agents/skills/miy-cli/SKILL.md). For
implementation, follow [.agents/skills/miy-app/SKILL.md](.agents/skills/miy-app/SKILL.md).
Do not connect a personal business workspace or load real records into this project.
