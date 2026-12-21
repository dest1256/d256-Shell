// Colour schemes (values as shipped with Windows Terminal).
import type { ITheme } from '@xterm/xterm';

export interface Scheme {
  id: string;
  name: string;
  theme: ITheme;
}

const mk = (
  id: string,
  name: string,
  bg: string,
  fg: string,
  c: [string, string, string, string, string, string, string, string],
  b: [string, string, string, string, string, string, string, string],
  cursor = fg,
  selection = 'rgba(255,255,255,0.25)',
): Scheme => ({
  id,
  name,
  theme: {
    background: bg,
    foreground: fg,
    cursor,
    cursorAccent: bg,
    selectionBackground: selection,
    black: c[0],
    red: c[1],
    green: c[2],
    yellow: c[3],
    blue: c[4],
    magenta: c[5],
    cyan: c[6],
    white: c[7],
    brightBlack: b[0],
    brightRed: b[1],
    brightGreen: b[2],
    brightYellow: b[3],
    brightBlue: b[4],
    brightMagenta: b[5],
    brightCyan: b[6],
    brightWhite: b[7],
  },
});

export const SCHEMES: Scheme[] = [
  mk('campbell', 'Campbell', '#0C0C0C', '#CCCCCC', ['#0C0C0C', '#C50F1F', '#13A10E', '#C19C00', '#0037DA', '#881798', '#3A96DD', '#CCCCCC'], ['#767676', '#E74856', '#16C60C', '#F9F1A5', '#3B78FF', '#B4009E', '#61D6D6', '#F2F2F2'], '#FFFFFF'),
  mk('onehalfdark', 'One Half Dark', '#282C34', '#DCDFE4', ['#282C34', '#E06C75', '#98C379', '#E5C07B', '#61AFEF', '#C678DD', '#56B6C2', '#DCDFE4'], ['#5A6374', '#E06C75', '#98C379', '#E5C07B', '#61AFEF', '#C678DD', '#56B6C2', '#DCDFE4'], '#A3B3CC'),
  mk('onehalflight', 'One Half Light', '#FAFAFA', '#383A42', ['#383A42', '#E45649', '#50A14F', '#C18301', '#0184BC', '#A626A4', '#0997B3', '#FAFAFA'], ['#4F525D', '#DF6C75', '#98C379', '#E4C07A', '#61AFEF', '#C577DD', '#56B5C1', '#FFFFFF'], '#4F525D', 'rgba(0,0,0,0.2)'),
  mk('tangodark', 'Tango Dark', '#000000', '#D3D7CF', ['#000000', '#CC0000', '#4E9A06', '#C4A000', '#3465A4', '#75507B', '#06989A', '#D3D7CF'], ['#555753', '#EF2929', '#8AE234', '#FCE94F', '#729FCF', '#AD7FA8', '#34E2E2', '#EEEEEC'], '#FFFFFF'),
  mk('solarizeddark', 'Solarized Dark', '#002B36', '#839496', ['#002B36', '#DC322F', '#859900', '#B58900', '#268BD2', '#D33682', '#2AA198', '#EEE8D5'], ['#073642', '#CB4B16', '#586E75', '#657B83', '#839496', '#6C71C4', '#93A1A1', '#FDF6E3'], '#839496'),
  mk('dracula', 'Dracula', '#282A36', '#F8F8F2', ['#21222C', '#FF5555', '#50FA7B', '#F1FA8C', '#BD93F9', '#FF79C6', '#8BE9FD', '#F8F8F2'], ['#6272A4', '#FF6E6E', '#69FF94', '#FFFFA5', '#D6ACFF', '#FF92DF', '#A4FFFF', '#FFFFFF']),
  mk('nord', 'Nord', '#2E3440', '#D8DEE9', ['#3B4252', '#BF616A', '#A3BE8C', '#EBCB8B', '#81A1C1', '#B48EAD', '#88C0D0', '#E5E9F0'], ['#4C566A', '#BF616A', '#A3BE8C', '#EBCB8B', '#81A1C1', '#B48EAD', '#8FBCBB', '#ECEFF4']),
  mk('gruvboxdark', 'Gruvbox Dark', '#282828', '#EBDBB2', ['#282828', '#CC241D', '#98971A', '#D79921', '#458588', '#B16286', '#689D6A', '#A89984'], ['#928374', '#FB4934', '#B8BB26', '#FABD2F', '#83A598', '#D3869B', '#8EC07C', '#EBDBB2']),
  mk('gruvboxlight', 'Gruvbox Light', '#FBF1C7', '#3C3836', ['#FBF1C7', '#CC241D', '#98971A', '#D79921', '#458588', '#B16286', '#689D6A', '#7C6F64'], ['#928374', '#9D0006', '#79740E', '#B57614', '#076678', '#8F3F71', '#427B58', '#3C3836'], '#3C3836', 'rgba(0,0,0,0.2)'),
  mk('solarizedlight', 'Solarized Light', '#FDF6E3', '#657B83', ['#073642', '#DC322F', '#859900', '#B58900', '#268BD2', '#D33682', '#2AA198', '#EEE8D5'], ['#002B36', '#CB4B16', '#586E75', '#657B83', '#839496', '#6C71C4', '#93A1A1', '#FDF6E3'], '#657B83', 'rgba(0,0,0,0.18)'),
  mk('monokai', 'Monokai', '#272822', '#F8F8F2', ['#272822', '#F92672', '#A6E22E', '#F4BF75', '#66D9EF', '#AE81FF', '#A1EFE4', '#F8F8F2'], ['#75715E', '#F92672', '#A6E22E', '#F4BF75', '#66D9EF', '#AE81FF', '#A1EFE4', '#F9F8F5']),
  mk('tokyonight', 'Tokyo Night', '#1A1B26', '#C0CAF5', ['#15161E', '#F7768E', '#9ECE6A', '#E0AF68', '#7AA2F7', '#BB9AF7', '#7DCFFF', '#A9B1D6'], ['#414868', '#F7768E', '#9ECE6A', '#E0AF68', '#7AA2F7', '#BB9AF7', '#7DCFFF', '#C0CAF5']),
  mk('catppuccinmocha', 'Catppuccin Mocha', '#1E1E2E', '#CDD6F4', ['#45475A', '#F38BA8', '#A6E3A1', '#F9E2AF', '#89B4FA', '#F5C2E7', '#94E2D5', '#BAC2DE'], ['#585B70', '#F38BA8', '#A6E3A1', '#F9E2AF', '#89B4FA', '#F5C2E7', '#94E2D5', '#A6ADC8']),
  mk('catppuccinlatte', 'Catppuccin Latte', '#EFF1F5', '#4C4F69', ['#5C5F77', '#D20F39', '#40A02B', '#DF8E1D', '#1E66F5', '#EA76CB', '#179299', '#ACB0BE'], ['#6C6F85', '#D20F39', '#40A02B', '#DF8E1D', '#1E66F5', '#EA76CB', '#179299', '#BCC0CC'], '#4C4F69', 'rgba(0,0,0,0.18)'),
  mk('githubdark', 'GitHub Dark', '#0D1117', '#C9D1D9', ['#484F58', '#FF7B72', '#3FB950', '#D29922', '#58A6FF', '#BC8CFF', '#39C5CF', '#B1BAC4'], ['#6E7681', '#FFA198', '#56D364', '#E3B341', '#79C0FF', '#D2A8FF', '#56D4DD', '#F0F6FC']),
  mk('githublight', 'GitHub Light', '#FFFFFF', '#24292F', ['#24292F', '#CF222E', '#116329', '#4D2D00', '#0969DA', '#8250DF', '#1B7C83', '#6E7781'], ['#57606A', '#A40E26', '#1A7F37', '#633C01', '#218BFF', '#A475F9', '#3192AA', '#8C959F'], '#24292F', 'rgba(0,0,0,0.18)'),
  mk('tomorrownight', 'Tomorrow Night', '#1D1F21', '#C5C8C6', ['#1D1F21', '#CC6666', '#B5BD68', '#F0C674', '#81A2BE', '#B294BB', '#8ABEB7', '#C5C8C6'], ['#969896', '#CC6666', '#B5BD68', '#F0C674', '#81A2BE', '#B294BB', '#8ABEB7', '#FFFFFF']),
  mk('materialocean', 'Material Ocean', '#0F111A', '#8F93A2', ['#000000', '#F07178', '#C3E88D', '#FFCB6B', '#82AAFF', '#C792EA', '#89DDFF', '#EEFFFF'], ['#546E7A', '#F07178', '#C3E88D', '#FFCB6B', '#82AAFF', '#C792EA', '#89DDFF', '#FFFFFF']),
  mk('ayudark', 'Ayu Dark', '#0A0E14', '#B3B1AD', ['#01060E', '#EA6C73', '#91B362', '#F9AF4F', '#53BDFA', '#FAE994', '#90E1C6', '#C7C7C7'], ['#686868', '#F07178', '#C2D94C', '#FFB454', '#59C2FF', '#FFEE99', '#95E6CB', '#FFFFFF']),
  mk('ayulight', 'Ayu Light', '#FAFAFA', '#5C6166', ['#000000', '#F07171', '#86B300', '#F2AE49', '#399EE6', '#A37ACC', '#4CBF99', '#C7C7C7'], ['#686868', '#F07171', '#86B300', '#F2AE49', '#399EE6', '#A37ACC', '#4CBF99', '#FFFFFF'], '#5C6166', 'rgba(0,0,0,0.18)'),
  mk('everforest', 'Everforest Dark', '#2D353B', '#D3C6AA', ['#475258', '#E67E80', '#A7C080', '#DBBC7F', '#7FBBB3', '#D699B6', '#83C092', '#D3C6AA'], ['#475258', '#E67E80', '#A7C080', '#DBBC7F', '#7FBBB3', '#D699B6', '#83C092', '#D3C6AA']),
  mk('rosepine', 'Rosé Pine', '#191724', '#E0DEF4', ['#26233A', '#EB6F92', '#31748F', '#F6C177', '#9CCFD8', '#C4A7E7', '#EBBCBA', '#E0DEF4'], ['#6E6A86', '#EB6F92', '#31748F', '#F6C177', '#9CCFD8', '#C4A7E7', '#EBBCBA', '#E0DEF4']),
  mk('zenburn', 'Zenburn', '#3F3F3F', '#DCDCCC', ['#4D4D4D', '#705050', '#60B48A', '#F0DFAF', '#506070', '#DC8CC3', '#8CD0D3', '#DCDCCC'], ['#709080', '#DCA3A3', '#C3BF9F', '#E0CF9F', '#94BFF3', '#EC93D3', '#93E0E3', '#FFFFFF']),
  mk('cobalt2', 'Cobalt2', '#193549', '#FFFFFF', ['#000000', '#FF0000', '#38DE21', '#FFE50A', '#1460D2', '#FF005D', '#00BBBB', '#BBBBBB'], ['#555555', '#F40E17', '#3BD01D', '#EDC809', '#5555FF', '#FF55FF', '#6AE3FA', '#FFFFFF']),
  mk('nightowl', 'Night Owl', '#011627', '#D6DEEB', ['#011627', '#EF5350', '#22DA6E', '#ADDB67', '#82AAFF', '#C792EA', '#21C7A8', '#FFFFFF'], ['#575656', '#EF5350', '#22DA6E', '#FFEB95', '#82AAFF', '#C792EA', '#7FDBCA', '#FFFFFF']),
  mk('oceanicnext', 'Oceanic Next', '#1B2B34', '#C0C5CE', ['#1B2B34', '#EC5F67', '#99C794', '#FAC863', '#6699CC', '#C594C5', '#5FB3B3', '#C0C5CE'], ['#65737E', '#EC5F67', '#99C794', '#FAC863', '#6699CC', '#C594C5', '#5FB3B3', '#D8DEE9']),
  mk('matrix', 'Matrix', '#000000', '#00FF41', ['#000000', '#FF3B3B', '#00FF41', '#CFFF00', '#00B3FF', '#C000FF', '#00FFD5', '#B8FFB8'], ['#0B3D0B', '#FF6B6B', '#5DFF80', '#E6FF5C', '#5CC8FF', '#D98CFF', '#5CFFE6', '#FFFFFF']),
  mk('amber', 'Amber', '#1A1000', '#FFB000', ['#1A1000', '#FF5F3B', '#A6D600', '#FFB000', '#D9902B', '#E0764A', '#D4B24C', '#FFD37A'], ['#6B4A00', '#FF8566', '#C5F03B', '#FFD24D', '#F0B04D', '#F09A70', '#E8CF7A', '#FFF1D0']),
  mk('redalert', 'Red Alert', '#2A0A0A', '#F0DADA', ['#2A0A0A', '#FF5F5F', '#8FBF7F', '#E6C07B', '#6F9FD8', '#C678DD', '#56B6C2', '#E8D5D5'], ['#5C3A3A', '#FF8080', '#A8D99A', '#F5D78E', '#8DB8F0', '#D79BEA', '#7FD0DA', '#FFF1F1']),
];

export function schemeById(id: string): Scheme {
  return SCHEMES.find((s) => s.id === id) ?? SCHEMES[0];
}
