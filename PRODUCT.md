# Product

<!-- impeccable:product-schema 1 -->

<!-- Inferred from the repository, the desktop application and the approved migration ADR; not yet confirmed in an interview. -->

## Platform

web

## Users

IT administrators and application packagers who prepare Windows software for unattended deployment. They work at a desk on a large screen, usually with an installer, vendor documentation and a test machine open next to the editor, and often repeat the same kind of package many times.

## Product Purpose

Build PSAppDeployToolkit v4 packages visually: arrange installation, uninstall and repair steps, set conditions, check the result, and produce the script, documentation, `.intunewin` package or Intune upload without writing the PowerShell by hand. Success is a correct package in minutes, with nothing lost compared to the desktop editor.

## Positioning

Edits real PSADT project folders and databases that the desktop editor and PSADT itself understand. The generated script is the same one the desktop editor produced.

## Operating Context

Windows estates managed with Microsoft Intune or remote PowerShell. Installers are `.msi` or `.exe`, often hundreds of megabytes. The web application cannot run anything on the administrator's computer, so local, Windows Sandbox and remote runs are downloaded as ready-to-run kits.

## Capabilities and Constraints

Projects, action sequences with undo and redo, a command library, a property inspector, a condition builder, script preview and checks, project files, MSI, EXE and WinGet import, detection rules, PDF documentation, Intune packaging and upload, run kits, and a CMTrace log reader. Sign-in is required; each user sees only their own projects. Terminology follows PSADT: step, action, command, sequence, detection rule, deploy mode.

## Brand Commitments

Name: Deployment Editor. Existing application icon (`assets/`) and primary blue (`#157EFB`). Plain, factual voice.

## Evidence on Hand

The bundled demo project (`Test/`), the command catalog (134 commands with parameter descriptions) and the PSADT framework. No testimonials, metrics or customers.

## Product Principles

- The sequence is the document; everything else supports it.
- Never lose work: every change is saved and can be undone.
- Say what will happen before it happens, especially for anything that runs on a machine or reaches Intune.
- Keyboard users can do everything a mouse user can.

## Accessibility & Inclusion

WCAG 2.2 AA, full keyboard operation, visible focus, `prefers-reduced-motion`, light and dark themes.
