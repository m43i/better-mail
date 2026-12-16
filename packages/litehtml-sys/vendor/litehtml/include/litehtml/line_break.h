#ifndef LH_LINE_BREAK_H
#define LH_LINE_BREAK_H

#include <cstdint>

// Better Mail: the places inside a run of text where a line can end, apart from spaces.
namespace litehtml
{
	/**
	 * Whether a line can end between two neighbouring characters, as Chromium decides it. U+FFFC
	 * stands for an image or another box.
	 *
	 * @param before2 the character before `before`, or 0
	 * @param before the last character of the line
	 * @param after the first character of the next line
	 */
	bool can_break_between(char32_t before2, char32_t before, char32_t after);
}

#endif // LH_LINE_BREAK_H
