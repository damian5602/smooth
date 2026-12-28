# Prompts, issues and pull requests

Use one request per problem. A short example helps someone reproduce a bug or understand a change.
These screenshots use sample data from Smooth 0.6.22.

## Write a change prompt

Describe the starting view, the action and what should happen. Include any behaviour that must stay the same.
Paste the prompt into your coding assistant or the **Feature request** form. Smooth itself does not run prompts.

> In Settings → Appearance, add a reset button next to Blur. When I click it, return blur to 45% and update the
> preview immediately. Keep my transparency, theme and accent. After reopening Settings, blur should still be 45%.

![The two sliders and their live preview in Appearance](releases/0.6.22/settings-look.png)

To share a reusable prompt, put it in a Markdown file under `docs/prompts/`, give it a descriptive name such as
`reset-blur.md`, and link it from this guide in your pull request. Include an example input and a way to check the result.

## File an issue

1. Check the version in **Settings → About**. Search open and closed issues for the same symptom first.
2. In [damian5602/smooth](https://github.com/damian5602/smooth), open **Issues → New issue**. Choose **Bug report** for a failure or **Feature request** for a proposed change.
3. Give it a searchable title. For a bug, list the smallest set of steps that reproduces it. Include the expected result, what actually happened and how often.
4. Add the Windows build from `winver`, the Smooth version, display scaling and any relevant device or app. State whether it also happens with `smooth.exe --try` if you checked.
5. Paste a screenshot into the description or drag the image into the attachment field. A short recording is useful for delays and animation problems. Review the preview before submitting.

### Example bug report

> **The pill shows 0% during an active Steam download**
>
> Smooth 0.6.22, Windows 11, one display at 125%, Steam.
>
> Start a large Steam download. Wait until Steam shows progress, then open the pill.
>
> Expected progress to match the latest Steam reading, with ≈ on estimated values.
>
> Observed 0% for 30 seconds while Steam reached 12%. Reproduced twice after resuming a paused download.

The following image shows the expected layout. In a real report, attach the screen where the failure occurs.

<img src="releases/0.6.22/home-downloads.png" width="420" alt="Download rows showing the source, progress, speed, size and time remaining">

### Before sharing

Crop to the affected view. Hide names, calendar entries, notifications, file paths, IP addresses, printer camera images and access codes.
Never attach your entire configuration, credentials or clipboard history. Review crash logs for personal information before sharing a short excerpt.

## Submit a pull request

Create a branch from this fork's main branch. Follow [the build and test instructions](../CONTRIBUTING.md).
Select **damian5602/smooth → main** as the base when opening the pull request. Link the related issue and describe how you tested it.
For a visual change include before and after screenshots in English with the same theme, scale and sample data.
For example, run the following command on each build with a different output file name.

```powershell
.\target\release\smooth.exe --render settings-look appearance.png en light scale=1.5
```

Update the relevant image in the [main README](../README.md) when its view changes. Add English screenshots to the
[release notes](../CHANGELOG.md) for the next version. Keep screenshots from previous releases intact.
