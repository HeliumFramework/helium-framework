# About Agent Skills — GitHub Copilot

- **Organização / Autor:** Microsoft / GitHub
- **Fonte original:** https://docs.github.com/en/copilot/concepts/customizations/agent-skills
- **Capturado em:** 2026-12-21

---
# Agent skills

Give Copilot repeatable workflows with task-specific instructions, scripts, and resources.

[View as Markdown (opens in new tab)Open page in another tab](/api/article/body?pathname=/en/copilot/concepts/customizations/agent-skills)[Ask Copilot (opens in new tab)Open directly in Copilot Chat](https://github.com/copilot?prompt=I%20need%20help%20with%20this%20GitHub%20Docs%20page%3A%20https%3A%2F%2Fdocs.github.com%2Fen%2Fcopilot%2Fconcepts%2Fcustomizations%2Fagent-skills.md)

## Who can use this feature?

Copilot cloud agent is available for all paid Copilot plans.

The agent is available in all repositories stored on GitHub, except repositories owned by managed user accounts and where it has been explicitly disabled.

GitHub Copilot CLI is available with all Copilot plans. If you receive Copilot from an organization, the Copilot CLI policy must be enabled in the organization's settings.
[Sign up for Copilot](https://github.com/features/copilot/plans?ref_product=copilot&ref_type=purchase&ref_style=button)

## In this article

## About agent skills

Agent skills are folders of instructions, scripts, and resources that Copilot can load when relevant to improve its performance in specialized tasks. The Agent Skills specification is an [open standard](https://github.com/agentskills/agentskills), used by a range of different AI systems.

You can create your own skills to teach Copilot to perform tasks in a specific, repeatable way—or use skills shared online, for example in the [anthropics/skills](https://github.com/anthropics/skills) repository or GitHub's community-created [github/awesome-copilot](https://github.com/github/awesome-copilot) collection.

For example, a skill for writing release notes can include your team's template, a script for gathering changes, and instructions for grouping them. The agent loads those resources when working on release notes, rather than including the whole workflow in every conversation.

## Where you can use agent skills

You can use agent skills with:

- The GitHub Copilot app.

- GitHub Copilot CLI.

- Copilot cloud agent and Copilot code review on GitHub.com.

- Agent mode in Visual Studio Code, Visual Studio, and JetBrains IDEs.

IDE support depends on the version you use. See [Copilot feature matrix](/en/copilot/reference/copilot-feature-matrix).

## Finding and storing skills

You can also use gh skill in GitHub CLI to discover and install skills from GitHub repositories. For more information, see [Adding agent skills for GitHub Copilot](/en/copilot/how-tos/copilot-on-github/customize-copilot/customize-cloud-agent/add-skills#managing-skills-with-github-cli).

Copilot supports:

- Project skills, stored in your repository (.github/skills, .claude/skills, or .agents/skills)

- Personal skills, stored in your home directory and shared across projects (~/.copilot/skills or ~/.agents/skills) To make personal skills available in cloud sandbox sessions, include them in .copilot/skills in your dotfiles repository. This does not apply to GitHub Actions-based sessions. See [Personalizing your cloud sessions](/en/copilot/how-tos/copilot-on-github/customize-copilot/customize-cloud-agent/personalize-cloud-sessions).

Supported locations depend on the surface. Use its setup guide to choose a location rather than assuming that a personal skill is available to an agent running in the cloud.

## Next steps

To create or add agent skills, see:

- [Adding agent skills for GitHub Copilot](/en/copilot/how-tos/copilot-on-github/customize-copilot/customize-cloud-agent/add-skills)

- [Adding agent skills for GitHub Copilot CLI](/en/copilot/how-tos/copilot-cli/customize-copilot/add-skills)

- [Customizing the GitHub Copilot app](/en/copilot/how-tos/github-copilot-app/customize-github-copilot-app)

- [Copilot customization cheat sheet](/en/copilot/reference/customization-cheat-sheet)
