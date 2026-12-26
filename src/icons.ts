import overview from "@phosphor-icons/core/assets/regular/squares-four.svg";
import project from "@phosphor-icons/core/assets/regular/code-block.svg";
import ai from "@phosphor-icons/core/assets/regular/sparkle.svg";
import folder from "@phosphor-icons/core/assets/regular/folder-open.svg";
import disk from "@phosphor-icons/core/assets/regular/hard-drive.svg";
import computer from "@phosphor-icons/core/assets/regular/desktop.svg";
import details from "@phosphor-icons/core/assets/regular/sliders-horizontal.svg";
import shield from "@phosphor-icons/core/assets/regular/shield-check.svg";
import arrow from "@phosphor-icons/core/assets/regular/arrow-right.svg";
import file from "@phosphor-icons/core/assets/regular/file.svg";
import sidebar from "@phosphor-icons/core/assets/regular/sidebar-simple.svg";
import minimize from "@phosphor-icons/core/assets/regular/minus.svg";
import maximize from "@phosphor-icons/core/assets/regular/square.svg";
import restore from "@phosphor-icons/core/assets/regular/copy-simple.svg";
import close from "@phosphor-icons/core/assets/regular/x.svg";
import plus from "@phosphor-icons/core/assets/regular/plus.svg";
import history from "@phosphor-icons/core/assets/regular/chart-bar.svg";
import usage from "@phosphor-icons/core/assets/regular/chart-line-up.svg";
import limits from "@phosphor-icons/core/assets/regular/circles-three.svg";
import clock from "@phosphor-icons/core/assets/regular/clock.svg";
import link from "@phosphor-icons/core/assets/regular/link.svg";
import warning from "@phosphor-icons/core/assets/regular/warning.svg";
import check from "@phosphor-icons/core/assets/regular/check-circle.svg";

const icons = { clock, link, warning, check, overview, project, ai, folder, disk, computer, details, shield, arrow, file, sidebar, minimize, maximize, restore, close, plus, history, usage, limits };
export type IconName = keyof typeof icons;
export function icon(name: IconName, className = "ui-icon"): HTMLImageElement {
  const image = document.createElement("img"); image.src = icons[name]; image.alt = "";
  image.className = className; image.width = 20; image.height = 20; image.setAttribute("aria-hidden", "true"); return image;
}
