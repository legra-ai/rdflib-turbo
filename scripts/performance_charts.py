"""Export reproducible light/dark SVG benchmark charts for GraphArch."""

import argparse
import hashlib
import json
import textwrap
from dataclasses import asdict
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
from performance_chart_data import load

ROOT = Path(__file__).resolve().parents[1]
SOURCES = (
    "README.md",
    "docs/benchmarks/nt-2026-10-23.json",
    "docs/benchmarks/published-trio-2026-12-04.json",
)


def draw_axis(ax, plot, palette, foreground, index=None):
    labels = plot.labels if index is None else (plot.labels[index],)
    count = len(plot.series)
    height = 0.72 / count
    maximum = max(
        value
        for _, values in plot.series
        for value in (values if index is None else (values[index],))
    )
    for arm, (name, values) in enumerate(plot.series):
        selected = values if index is None else (values[index],)
        positions = [row + (arm - (count - 1) / 2) * height for row in range(len(labels))]
        color = palette[arm] if count == 3 else palette[0 if arm == 0 else 2]
        ax.barh(
            positions,
            selected,
            height=height * 0.86,
            label=name,
            color=color,
            hatch="//" if arm == 0 else None,
            edgecolor=foreground,
            linewidth=0.35,
        )
        for position, value in zip(positions, selected, strict=True):
            ax.text(
                value + maximum * 0.025,
                position,
                f"{value:,.2f}",
                va="center",
                color=foreground,
                fontsize=10,
            )
    ax.set_xlim(0, maximum * 1.3)
    ax.set_yticks(range(len(labels)), labels)
    ax.invert_yaxis()
    ax.set_xlabel(f"{plot.unit} · Lower is better", labelpad=8)
    ax.grid(axis="x", alpha=0.18)
    ax.set_axisbelow(True)
    for side in ("top", "right", "left"):
        ax.spines[side].set_visible(False)
    ax.spines["bottom"].set_color(foreground)
    ax.tick_params(axis="both", length=0, pad=8)
    if index is not None:
        ax.set_title(plot.labels[index], loc="left", fontsize=12, pad=10)
        ax.set_yticks([])


def render(plots, output, root):
    output.mkdir(parents=True, exist_ok=True)
    for theme in ("light", "dark"):
        background = "#ffffff" if theme == "light" else "#101827"
        foreground = "#243247" if theme == "light" else "#e5edf8"
        palette = (
            ("#94a3b8", "#d97706", "#0f766e")
            if theme == "light"
            else ("#94a3b8", "#fbbf24", "#2dd4bf")
        )
        style = {
            "svg.fonttype": "none",
            "svg.hashsalt": "rdflib-turbo-performance",
            "font.family": "DejaVu Sans",
            "font.size": 11,
            "text.color": foreground,
            "axes.labelcolor": foreground,
            "xtick.color": foreground,
            "ytick.color": foreground,
            "figure.facecolor": background,
            "axes.facecolor": background,
        }
        with plt.rc_context(style):
            for plot in plots:
                panels = len(plot.labels) if plot.facets else 1
                height = 2.4 * panels + 1.5 if plot.facets else max(4.6, len(plot.labels) * 0.6 + 2)
                fig, axes = plt.subplots(panels, 1, figsize=(10, height), squeeze=False)
                fig.suptitle(plot.title, x=0.03, y=0.98, ha="left", fontsize=17, weight="bold")
                fig.text(0.03, 0.93, plot.subtitle, va="top", fontsize=9)
                for index, ax in enumerate(axes[:, 0]):
                    draw_axis(ax, plot, palette, foreground, index if plot.facets else None)
                handles, labels = axes[0, 0].get_legend_handles_labels()
                labels = [textwrap.fill(label, 36) for label in labels]
                fig.legend(
                    handles,
                    labels,
                    loc="lower center",
                    ncol=len(labels),
                    frameon=False,
                    fontsize=9,
                    bbox_to_anchor=(0.5, 0.01),
                )
                fig.subplots_adjust(
                    left=0.24 if not plot.facets else 0.08,
                    right=0.96,
                    bottom=0.28 if not plot.facets else 0.10,
                    top=0.76 if not plot.facets else 0.88,
                    hspace=1.1,
                )
                path = output / f"{plot.slug}-{theme}.svg"
                fig.savefig(
                    path,
                    format="svg",
                    metadata={
                        "Date": None,
                        "Type": None,
                        "Title": plot.title,
                        "Description": plot.subtitle,
                        "Creator": "rdflib-turbo measured benchmark chart renderer",
                    },
                )
                plt.close(fig)
    receipt = {
        "sources": {
            name: hashlib.sha256((root / name).read_bytes()).hexdigest() for name in SOURCES
        },
        "plots": [asdict(plot) for plot in plots],
        "note": "Each plot retains its measured versions and provenance; historical results are separate from the published trio run.",
    }
    (output / "chart-data.json").write_text(json.dumps(receipt, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    render(load(ROOT), args.output, ROOT)
