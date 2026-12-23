---
name: Deployment Editor
description: A quiet, dense workbench for building Windows deployment packages.
colors:
  primary: "oklch(0.52 0.19 258)"
  primary-dark-theme: "oklch(0.75 0.13 252)"
  bg: "oklch(0.985 0.004 255)"
  panel: "oklch(0.955 0.008 255)"
  text: "oklch(0.24 0.02 255)"
  muted: "oklch(0.46 0.025 255)"
  bad: "oklch(0.49 0.18 27)"
  warn: "oklch(0.5 0.11 65)"
typography:
  body:
    fontFamily: "IBM Plex Sans Variable, sans-serif"
    fontSize: "0.875rem"
    lineHeight: 1.45
  code:
    fontFamily: "IBM Plex Mono, monospace"
    fontSize: "0.8125rem"
  title:
    fontFamily: "IBM Plex Sans Variable, sans-serif"
    fontSize: "1.5rem"
rounded:
  md: "6px"
  lg: "10px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "24px"
components:
  button-primary:
    backgroundColor: "{colors.primary}"
    rounded: "{rounded.md}"
    padding: "4px 12px"
    height: "32px"
---

## Overview

An Operate surface: the sequence of steps is the document, and the chrome around it stays quiet. Familiar controls, a fixed rem type scale and tonal layers instead of cards. Both themes follow the operating system.

## Colors

Neutrals are tinted towards the brand blue (hue 255). The accent marks primary actions, the current selection and focus, and nothing else. Error, warning and hint colours always come with an icon or words. Tokens are defined with `light-dark()` in `apps/web/src/styles.css`.

## Typography

IBM Plex Sans for the interface, IBM Plex Mono only for code, paths and identifiers. Both are self-hosted.

## Layout

Editor: library (16rem), sequence (fluid), inspector (20–28rem). Below 70rem the toolbar keeps icons and their accessible names; below 52rem the panes stack.

## Elevation & Depth

Flat. Only menus and dialogs cast a shadow.

## Shapes

6px radius for controls and rows, 10px for dialogs. No side-stripe borders.

## Components

Native `dialog`, `details`, `select` and `progress`. Lucide icons at 1rem. Every control has hover, focus-visible and disabled states.

## Do's and Don'ts

- Do keep one primary button per view.
- Do say what a download or upload will do before it happens.
- Don't nest cards, use gradients or animate page load.
