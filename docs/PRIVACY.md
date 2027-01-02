# Codey privacy policy

## Local storage

Codey keeps conversations, tasks, drafts, provider settings, logs and artifacts on this computer. The default folder is %LOCALAPPDATA%\Codey. CODEY_HOME overrides it. Directly launched executables share the default location. Windows may redirect writes by an MSIX installation into that package’s private data folder. Windows protects stored API keys and local vault secret values with DPAPI (Keychain or libsecret on macOS/Linux). Chat text, task notes and logs can be readable to anyone using the same Windows profile. Keep secrets out of prompts, screenshots and command arguments.

## Network connections

You can use local task commands without an account. Installing an MSIX registers the application in Start and Installed apps. Codey requires the WebView2 Runtime. It does not enroll you in a cloud service.

- Connecting a provider can send credentials and model requests to that provider. During a chat the provider can receive conversation history, instructions, attachments, workspace content and tool results. Review your provider's terms before sharing data.
- Official includes a Supabase project address and public client key. Signing in contacts that project and the selected identity provider. Preferences and tasks have separate sync controls, initially off for new profiles. Synced tasks can include notes and deletion records. Disable sync in Settings before editing locally if you want to stop further transfers. Disabling sync does not erase previously synced data.
- Search can send queries to a configured SearXNG server and to DuckDuckGo. Sites you browse receive normal browser requests. Agents can see page contents and screenshots. Take control before entering sensitive data and leave sensitive pages before handing back control.
- Connected apps, MCP servers, shell commands, background jobs and scheduled tasks may contact additional services. Review tools and automation before enabling them. Use Ask for manual review. Browser profiles are temporary, but saved artifacts and logs can remain on disk.

## Service policies

Policies depend on which features and providers you use. See [Microsoft](https://privacy.microsoft.com/privacystatement), [Supabase](https://supabase.com/privacy), [OpenAI](https://openai.com/policies/privacy-policy/), [Google](https://policies.google.com/privacy), [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement), [Linear](https://linear.app/privacy), [OpenRouter](https://openrouter.ai/privacy) and [DuckDuckGo](https://duckduckgo.com/privacy). Check the privacy notices of custom endpoints, browser sites and other services separately.

## Removing Codey

Stop jobs, disconnect accounts you no longer need and quit Codey. For the MSIX or an older MSI installation, use Windows Settings > Apps > Installed apps > Codey (or Codey Community) > Uninstall. For a portable copy, remove the extracted application files.

Back up your profile before switching installers or uninstalling. Windows may remove package-local data when you uninstall an MSIX. Profiles stored outside the package, external workspace files and cloud records can remain. Back up wanted data before removing a profile folder. Confirm the folder is dedicated to Codey, especially if you set CODEY_HOME. Revoke provider access separately and use the relevant service's data controls for remote records.
