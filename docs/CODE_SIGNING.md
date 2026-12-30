# Codey Windows package signing

The Official Windows x64 MSIX is prepared for Microsoft Store submission. Local packaging and CI create an unsigned candidate. They do not submit it, register certificates or claim Store approval. Microsoft signs MSIX packages for Store distribution under its [package requirements](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/app-package-requirements).

## Release review

Maintainers review contributions, dependencies and workflow changes. A release approver checks the source tag, version, Partner Center identity, manifest capabilities and extracted payload before submitting the candidate. Protect release accounts with multi-factor authentication. Link to the [privacy policy](PRIVACY.md) and state the signing status for each download.

Community uses a separate package identity for tests. For local deployment through App Installer, sign a copy with a trusted code-signing certificate whose subject matches the manifest Publisher. See [SignTool guidance](https://learn.microsoft.com/en-us/windows/msix/package/sign-app-package-using-signtool). Keep private keys outside this repository. A development certificate is for isolated testing only.

## Checking a download

```powershell
Get-FileHash -Algorithm SHA256 .\Codey-Windows-x64.msix
Get-AuthenticodeSignature .\Codey-Windows-x64.msix | Select-Object Status, SignerCertificate
```

Compare checksums only for the exact artifact. Signing changes the file and its SHA-256. A checksum alone cannot establish publisher identity. The portable EXE and ZIP are separate from the Store package and do not inherit its signature. Report discrepancies through the project's security reporting channel.
