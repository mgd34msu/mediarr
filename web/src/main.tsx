import { startI18n } from "./lib/i18n";
import { applyStoredTheme } from "./lib/theme";
import "./styles.css";

applyStoredTheme();

// The words of every screen are those of one language, read before the first screen is
// built: the application itself is loaded only once its catalogue is here.
void startI18n().then(() => import("./bootstrap"));
