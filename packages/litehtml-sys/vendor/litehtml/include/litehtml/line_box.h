#ifndef LH_LINE_BOX_H
#define LH_LINE_BOX_H

#include <memory>
#include <vector>
#include "css_properties.h"
#include "types.h"

// Better Mail: the lines of a block. litehtml added each word to its line as a separately allocated
// object and moved it on when a float or the next word said so. Now the inline content of a block is
// one flat list, and a line is a range of it.
namespace litehtml
{
	class render_item;

	/**
	 * One piece of the inline content of a block.
	 */
	struct inline_piece
	{
		enum piece_kind
		{
			text,			// a word, or a part of one that a line can end after
			space,			// collapsible white space
			line_break,
			box,			// an image, an inline block or the like
			inline_start,	// the start and end of an inline element such as a link
			inline_end,
			floating
		};

		std::shared_ptr<render_item> el;
		piece_kind kind;
		pixel_t width = 0;
		bool is_rendered = false;	// the box or float has its size, or the float its place

		inline_piece(const std::shared_ptr<render_item>& _el, piece_kind _kind) : el(_el), kind(_kind) {}

		bool is_content() const { return kind == text || kind == box; }
	};

	/**
	 * A line that is in place, relative to the block.
	 */
	struct line_box
	{
		pixel_t top = 0;
		pixel_t height = 0;
		pixel_t baseline = 0;	// distance from the bottom of the line

		pixel_t bottom() const { return top + height; }
	};

	/**
	 * Places the pieces of one line after another.
	 */
	class line_builder
	{
	public:
		struct line_place
		{
			pixel_t top;
			pixel_t left;
			pixel_t right;
			bool is_last;	// the last line of the block, or one that ends with a line break
		};

		// In standards mode a line is at least as tall as the font of its block. In the quirks modes
		// only text makes it so, and an image alone takes just its own height, except in a list item.
		/**
		 * @param is_strict every inline element has a line of its own font, not only those with text
		 * @param has_strut every line is at least as high as a line of the block's font
		 */
		line_builder(const css_properties& css, bool is_strict, bool has_strut) : m_css(css), m_is_strict(is_strict), m_has_strut(has_strut) {}

		line_box place(std::vector<inline_piece>& pieces, size_t first, size_t last, const line_place& place, const containing_block_context& container);

	private:
		const css_properties& m_css;
		const bool m_is_strict;
		const bool m_has_strut;
		std::vector<std::shared_ptr<render_item>> m_open;	// inline elements that go on in the next line
		std::vector<pixel_t> m_baselines;

		pixel_t place_horizontally(std::vector<inline_piece>& pieces, size_t first, size_t last, const line_place& place);
		line_box place_vertically(const std::vector<inline_piece>& pieces, size_t first, size_t last, const line_place& place);
	};
}

#endif //LH_LINE_BOX_H
