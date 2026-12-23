import { createTheme } from "@mui/material/styles";

export const QUINCI_TOKENS = {
  bgCanvas: "#F7F8FA",
  bgSidebar: "#F1F3F6",
  bgSurface: "#FFFFFF",
  bgSurfaceSubtle: "#F4F5F8",
  bgSurfaceHover: "#ECEFF4",
  inkPrimary: "#0B0F19",
  inkSecondary: "#475467",
  inkMuted: "#667085",
  border: "rgba(15, 23, 42, 0.09)",
  borderStrong: "rgba(15, 23, 42, 0.16)",
  accent: "#4F46E5",
  accentHover: "#4338CA",
  accentSoft: "rgba(79, 70, 229, 0.10)",
  accentInk: "#FFFFFF",
  success: "#059669",
  successSoft: "#ECFDF5",
  warning: "#D97706",
  warningSoft: "#FFFBEB",
  danger: "#DC2626",
  dangerSoft: "#FEF2F2",
  info: "#0284C7",
  infoSoft: "#F0F9FF",
  shadowXs: "0 1px 2px rgba(15, 23, 42, 0.04)",
  shadowSm: "0 1px 3px rgba(15, 23, 42, 0.06), 0 1px 2px rgba(15, 23, 42, 0.04)",
  shadowMd: "0 8px 24px -4px rgba(15, 23, 42, 0.08), 0 2px 6px -1px rgba(15, 23, 42, 0.04)",
} as const;

export const quinciMuiTheme = createTheme({
  palette: {
    mode: "light",
    primary: {
      main: QUINCI_TOKENS.accent,
      dark: QUINCI_TOKENS.accentHover,
      contrastText: QUINCI_TOKENS.accentInk,
    },
    secondary: {
      main: QUINCI_TOKENS.inkSecondary,
      contrastText: QUINCI_TOKENS.accentInk,
    },
    background: {
      default: QUINCI_TOKENS.bgCanvas,
      paper: QUINCI_TOKENS.bgSurface,
    },
    text: {
      primary: QUINCI_TOKENS.inkPrimary,
      secondary: QUINCI_TOKENS.inkSecondary,
    },
    divider: QUINCI_TOKENS.border,
    success: {
      main: QUINCI_TOKENS.success,
    },
    warning: {
      main: QUINCI_TOKENS.warning,
    },
    error: {
      main: QUINCI_TOKENS.danger,
    },
    info: {
      main: QUINCI_TOKENS.info,
    },
  },
  shape: {
    borderRadius: 8,
  },
  typography: {
    fontFamily: '"Inter Variable", "Segoe UI Variable", "Segoe UI", system-ui, sans-serif',
    fontSize: 13,
    h1: {
      fontSize: "1.375rem",
      fontWeight: 650,
      letterSpacing: "-0.025em",
      color: QUINCI_TOKENS.inkPrimary,
    },
    h2: {
      fontSize: "1.125rem",
      fontWeight: 600,
      letterSpacing: "-0.02em",
      color: QUINCI_TOKENS.inkPrimary,
    },
    h3: {
      fontSize: "0.875rem",
      fontWeight: 600,
      letterSpacing: "-0.01em",
      color: QUINCI_TOKENS.inkPrimary,
    },
    button: {
      textTransform: "none",
      fontWeight: 600,
      fontSize: "0.75rem",
    },
  },
  components: {
    MuiButton: {
      defaultProps: {
        disableElevation: true,
      },
      styleOverrides: {
        root: {
          borderRadius: 8,
          textTransform: "none",
          fontWeight: 600,
        },
        containedPrimary: {
          backgroundColor: QUINCI_TOKENS.accent,
          "&:hover": {
            backgroundColor: QUINCI_TOKENS.accentHover,
          },
        },
      },
    },
    MuiChip: {
      styleOverrides: {
        root: {
          borderRadius: 9999,
          fontWeight: 600,
          fontSize: "0.6875rem",
          height: 24,
        },
      },
    },
    MuiPaper: {
      defaultProps: {
        elevation: 0,
      },
      styleOverrides: {
        root: {
          backgroundImage: "none",
          borderColor: QUINCI_TOKENS.border,
        },
      },
    },
    MuiLinearProgress: {
      styleOverrides: {
        root: {
          height: 6,
          borderRadius: 9999,
          backgroundColor: QUINCI_TOKENS.bgSurfaceSubtle,
        },
        bar: {
          borderRadius: 9999,
        },
      },
    },
    MuiAlert: {
      styleOverrides: {
        root: {
          borderRadius: 12,
          border: `1px solid ${QUINCI_TOKENS.border}`,
          fontSize: "0.75rem",
        },
      },
    },
    MuiDivider: {
      styleOverrides: {
        root: {
          borderColor: QUINCI_TOKENS.border,
        },
      },
    },
  },
});
