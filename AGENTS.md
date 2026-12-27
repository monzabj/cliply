# Clipper releases

When shipping a feature or fix to Clipper, bump the app version in `package.json`, run the relevant checks and push the update to GitHub. The Windows release workflow on `main` builds and publishes the version. Verify the workflow and the public GitHub release before reporting completion.

A version for only some systems lists them in `clipperPlatforms` in `package.json`, for example `["linux"]`. Remove the field for a version that ships everywhere. Linux-only versions must never become GitHub's latest release, because Windows updates follow it. The workflow points the `latest-linux.yml` of the latest release to them, for Clipper 2.4.5. Their notes are in `packaging/LINUX-RELEASE.md`.

Keep the online installer download URL stable. Rebuild its executable only when the online installer itself changes. Documentation and tooling changes do not require a new app version.
