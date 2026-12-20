// Better Mail: intrinsic widths (CSS Sizing 3). litehtml found the width of shrink-to-fit boxes by
// laying them out in different widths, over and over at each level of nesting. One walk over the
// content gives the same two numbers for the whole document.
#include "render_item.h"
#include "render_block.h"
#include "render_block_context.h"
#include "render_inline_context.h"
#include "render_flex.h"
#include "document.h"
#include "element.h"
#include "line_break.h"
#include "utf8_strings.h"

using namespace litehtml;

namespace
{
	bool is_fixed(const css_length& len)
	{
		return !len.is_predefined() && len.units() != css_units_percentage;
	}
	bool is_percentage(const css_length& len)
	{
		return !len.is_predefined() && len.units() == css_units_percentage;
	}
	// Percentages of an unknown container count as nothing.
	pixel_t fixed(const css_length& len)
	{
		return is_fixed(len) ? len.val() : 0;
	}
	bool is_out_of_flow(const render_item& item)
	{
		return is_one_of(item.css().get_position(), element_position_absolute, element_position_fixed);
	}

	bool is_word(const render_item& item) { return item.css().get_display() == display_inline_text; }

	bool wraps(const render_item& item)
	{
		return item.css().wraps_lines();
	}

	/**
	 * Walks the inline content of a block and adds up its lines.
	 */
	class inline_measure
	{
		intrinsic_width m_width;
		pixel_t m_line = 0;			// the line if it never wraps
		pixel_t m_unbreakable = 0;	// since the last place a line can end
		pixel_t m_trailing_space = 0;
		pixel_t m_start_edges = 0;	// of inline elements that started after the last word
		pixel_t m_floats = 0;
		bool m_is_empty_line = true;
		bool m_ends_with_space = false;
		bool m_is_after_break = false;
		struct open_element
		{
			pixel_t end;				// its padding, border and margin there
			bool is_started = false;	// a word or space in it has come
			bool is_continued = false;	// the line started inside it
		};
		std::vector<open_element> m_open;
		std::shared_ptr<render_item> m_last;
		const bool m_holds_images;	// images do not break the lines of this block

		void end_run()
		{
			// Chromium leaves room for the end of every element that goes on from the line before.
			pixel_t end_edges = 0;
			for(auto& open : m_open)
			{
				if(open.is_continued) end_edges += open.end;
				open.is_continued = open.is_started;
			}
			m_width.min = std::max(m_width.min, m_unbreakable - m_trailing_space + end_edges);
			m_unbreakable = 0;
		}
		void end_line()
		{
			add_start_edges();
			end_run();
			m_width.max = std::max(m_width.max, m_line - m_trailing_space + m_floats);
			m_line = m_trailing_space = 0;
			m_ends_with_space = false;
			m_is_after_break = false;
			m_is_empty_line = true;
			m_last = nullptr;
		}
		void add(pixel_t width)
		{
			m_line += width;
			m_unbreakable += width;
		}
		void add_start_edges()
		{
			add(m_start_edges);
			m_start_edges = 0;
			for(auto& open : m_open) open.is_started = true;
		}
		// A word or a box comes next, and the elements that start in front of it go with it.
		void start_word(const std::shared_ptr<render_item>& next, bool can_end)
		{
			if(can_end) end_run();
			m_trailing_space = 0;
			m_ends_with_space = false;
			add_start_edges();
			m_is_empty_line = false;
			m_last = next;
		}

	public:
		inline_measure(pixel_t indent, pixel_t marker, bool holds_images) : m_holds_images(holds_images)
		{
			add(marker);
			// The first word can go below the marker.
			if(marker > 0) end_run();
			add(indent);
		}

		void add_content(render_item& parent)
		{
			for(const auto& child : parent.children())
			{
				const auto& css = child->css();
				if(css.get_display() == display_none || is_out_of_flow(*child)) continue;
				const bool is_space = child->src_el()->is_white_space();
				// Elements that end behind a line break end on its line.
				if(m_is_after_break && !is_space) end_line();
				if(css.get_float() != float_none)
				{
					const auto width = child->outer_width();
					m_width.min = std::max(m_width.min, width.min);
					m_floats += width.max;
				} else if(child->src_el()->is_break())
				{
					m_is_after_break = true;
				} else if(css.get_display() == display_inline)
				{
					const pixel_t start = !child->has_left_side() ? 0 :
							fixed(css.get_margins().left) + fixed(css.get_padding().left) + css.get_borders().left.width.val();
					const pixel_t end = !child->has_right_side() ? 0 :
							fixed(css.get_margins().right) + fixed(css.get_padding().right) + css.get_borders().right.width.val();
					m_start_edges += start;
					m_open.push_back({end});
					add_content(*child);
					m_open.pop_back();
					if(end != 0)
					{
						add_start_edges();
						add(end);
					}
				} else if(css.get_display() == display_inline_text)
				{
					if(child->src_el()->join_word()) add_text(child);
				} else
				{
					const bool is_held = m_holds_images && child->src_el()->is_replaced();
					start_word(child, !is_held && m_last && can_end_line(*m_last, *child));
					const auto width = child->outer_width();
					m_line += width.max;
					m_unbreakable += width.min;
				}
			}
		}

		void add_text(const std::shared_ptr<render_item>& text)
		{
			litehtml::size sz;
			text->src_el()->get_content_size(sz, 0);
			if(text->src_el()->is_white_space())
			{
				// Spaces at the start of a line and after other spaces take no room, but a line can
				// end at any of them.
				if(m_is_empty_line || m_is_after_break) return;
				if(!m_ends_with_space)
				{
					// In front of a space that does not wrap, a line can end behind an image or box only.
					const bool starts_line = !wraps(*text) && m_last && !is_word(*m_last) && can_end_line(*m_last, *text);
					if(starts_line) end_run();
					add_start_edges();
					add(sz.width);
					if(starts_line) m_unbreakable -= sz.width;
					m_trailing_space = sz.width;
					m_ends_with_space = true;
					m_last = text;
				} else if(wraps(*text))
				{
					add_start_edges();
					m_last = text;
				}
				return;
			}
			start_word(text, m_last && can_end_line(*m_last, *text));
			const pixel_t widest_letter = text->css().shrinks_words() && wraps(*text) ? text->src_el()->widest_letter() : sz.width;
			m_line += sz.width;
			if(widest_letter < sz.width)
			{
				m_unbreakable += widest_letter;
				end_run();
				m_unbreakable = widest_letter;
			} else
			{
				m_unbreakable += sz.width;
			}
		}

		intrinsic_width finish()
		{
			end_line();
			return m_width;
		}
	};
}

namespace
{
	// The innermost element around both
	std::shared_ptr<render_item> common_parent(const render_item& a, const render_item& b)
	{
		for(auto left = a.parent(); left; left = left->parent())
		{
			for(auto right = b.parent(); right; right = right->parent())
			{
				if(left == right) return left;
				if(right->css().get_display() != display_inline) break;
			}
			if(left->css().get_display() != display_inline) break;
		}
		return nullptr;
	}

	// Stands for an image or an inline block between characters.
	constexpr char32_t object_character = 0xFFFC;
}

bool litehtml::can_end_line(const render_item& before, const render_item& after)
{
	if(before.src_el()->is_space()) return wraps(before);
	const auto parent = before.parent();
	if(parent == after.parent())
	{
		// Text is split into the parts that a line can end between.
		if(is_word(before) && is_word(after)) return wraps(before);
		if(parent && !wraps(*parent)) return false;
	} else if(!(is_word(before) && wraps(before)))
	{
		const auto around = common_parent(before, after);
		if(around && !wraps(*around)) return false;
	}
	if(after.src_el()->is_space()) return true;

	// Parts in different elements join up.
	char32_t left[2] = {0, object_character};
	char32_t right = object_character;
	if(is_word(before))
	{
		string text;
		before.src_el()->get_text(text);
		const utf8_to_utf32 chars(text.c_str());
		const std::u32string_view view((const char32_t*) chars);
		if(view.empty()) return false;
		left[1] = view.back();
		if(view.size() > 1) left[0] = view[view.size() - 2];
	}
	if(is_word(after))
	{
		string text;
		after.src_el()->get_text(text);
		const utf8_to_utf32 chars(text.c_str());
		const std::u32string_view view((const char32_t*) chars);
		if(view.empty()) return false;
		right = view.front();
	}
	return can_break_between(left[0], left[1], right);
}

const intrinsic_width& render_item::content_width()
{
	const uint32_t pass = src_el()->get_document()->layout_pass();
	if(m_measured_in != pass)
	{
		m_content_width = measure_content();
		m_measured_in = pass;
	}
	return m_content_width;
}

intrinsic_width render_item::measure_content()
{
	intrinsic_width ret;
	if(src_el()->is_replaced())
	{
		litehtml::size natural;
		src_el()->get_content_size(natural, 0);
		pixel_t width = natural.width;
		const auto& css_height = css().get_height();
		if(is_fixed(css_height) && natural.height > 0)
		{
			const pixel_t edges = css().get_box_sizing() == box_sizing_border_box ?
					fixed(css().get_padding().top) + fixed(css().get_padding().bottom) +
					css().get_borders().top.width.val() + css().get_borders().bottom.width.val() : 0;
			pixel_t height = std::max((pixel_t) 0, css_height.val() - edges);
			if(is_fixed(css().get_max_height())) height = std::min(height, css().get_max_height().val());
			width = height * natural.width / natural.height;
		} else if(is_fixed(css().get_max_height()) && natural.height > css().get_max_height().val())
		{
			width = css().get_max_height().val() * natural.width / natural.height;
		}
		ret.min = ret.max = width;
	}
	return ret;
}

static bool is_keyword(const css_length& len, width_keyword keyword)
{
	return len.is_predefined() && len.predef() == keyword;
}

intrinsic_width render_item::outer_width()
{
	const auto& css = this->css();
	const bool is_table = is_one_of(css.get_display(), display_table, display_inline_table);
	const bool is_replaced = src_el()->is_replaced();
	const pixel_t edges = fixed(css.get_padding().left) + fixed(css.get_padding().right) + m_borders.left + m_borders.right;
	const pixel_t inside = css.get_box_sizing() == box_sizing_border_box ? edges : 0;
	const auto content_box = [&](const css_length& len) { return std::max((pixel_t) 0, len.val() - inside); };

	intrinsic_width ret = content_width();
	const intrinsic_width content = ret;
	if(is_fixed(css.get_width()))
	{
		ret.min = ret.max = content_box(css.get_width());
	} else if(is_keyword(css.get_width(), width_min_content)) ret.max = ret.min;
	else if(is_keyword(css.get_width(), width_max_content)) ret.min = ret.max;
	if(is_keyword(css.get_max_width(), width_min_content)) ret.max = ret.min = std::min(ret.min, content.min);
	if(is_keyword(css.get_min_width(), width_max_content)) ret.min = ret.max = std::max(ret.max, content.max);
	if(is_fixed(css.get_max_width()))
	{
		const pixel_t limit = content_box(css.get_max_width());
		ret.min = std::min(ret.min, limit);
		ret.max = std::min(ret.max, limit);
	}
	// An image sized by its container shrinks with it.
	if(is_replaced && (is_percentage(css.get_width()) || is_percentage(css.get_max_width())))
	{
		ret.min = 0;
	}
	// Unlike with a percentage, only a large image gives way to what stands beside it in a table.
	if(is_replaced && is_keyword(css.get_max_width(), width_stretch))
	{
		ret.min = std::min(ret.min, src_el()->get_document()->window_width() / 4);
	}
	if(is_fixed(css.get_min_width()))
	{
		const pixel_t limit = content_box(css.get_min_width());
		ret.min = std::max(ret.min, limit);
		ret.max = std::max(ret.max, limit);
	}
	if(is_table)
	{
		ret.min = std::max(ret.min, content.min);
		ret.max = std::max(ret.max, content.min);
	}
	const pixel_t margins = fixed(css.get_margins().left) + fixed(css.get_margins().right);
	ret.min = std::max((pixel_t) 0, ret.min + edges + margins);
	ret.max = std::max((pixel_t) 0, ret.max + edges + margins);
	return ret;
}

intrinsic_width render_item_block_context::measure_content()
{
	intrinsic_width ret;
	pixel_t left_floats = 0;
	pixel_t right_floats = 0;
	for(const auto& el : m_children)
	{
		const auto& css = el->css();
		if(css.get_display() == display_none || is_out_of_flow(*el)) continue;
		const auto width = el->outer_width();
		ret.min = std::max(ret.min, width.min);
		if(is_one_of(css.get_clear(), clear_left, clear_both)) left_floats = 0;
		if(is_one_of(css.get_clear(), clear_right, clear_both)) right_floats = 0;
		if(css.get_float() != float_none)
		{
			(css.get_float() == float_left ? left_floats : right_floats) += width.max;
			ret.max = std::max(ret.max, left_floats + right_floats);
		} else
		{
			const bool stands_beside_floats = el->src_el()->is_block_formatting_context() || el->src_el()->is_replaced() ||
					css.get_display() == display_table || el->src_el()->tag() == empty_id;
			ret.max = std::max(ret.max, width.max + (stands_beside_floats ? left_floats + right_floats : 0));
			left_floats = right_floats = 0;
		}
	}
	return ret;
}

intrinsic_width render_item_inline_context::measure_content()
{
	// In quirks mode, images in a cell of auto width stay on one line when the cell is measured.
	// https://quirks.spec.whatwg.org/#the-table-cell-width-calculation-quirk
	bool holds_images = false;
	if(src_el()->get_document()->mode() == quirks_mode)
	{
		const render_item* cell = this;
		std::shared_ptr<render_item> up;
		while(cell && cell->src_el()->tag() == empty_id && cell->css().get_display() == display_block)
		{
			up = cell->parent();
			cell = up.get();
		}
		holds_images = cell && cell->css().get_display() == display_table_cell && cell->css().get_width().is_predefined();
	}
	inline_measure lines(fixed(css().get_text_indent()), inside_marker_width(), holds_images);
	lines.add_content(*this);
	return lines.finish();
}

intrinsic_width render_item_flex::measure_content()
{
	const bool is_row = is_one_of(css().get_flex_direction(), flex_direction_row, flex_direction_row_reverse);
	const bool wraps = css().get_flex_wrap() != flex_wrap_nowrap;
	const pixel_t gap = fixed(css().get_column_gap());
	bool is_first = true;
	intrinsic_width ret;
	for(const auto& el : m_children)
	{
		if(el->css().get_display() == display_none || is_out_of_flow(*el)) continue;
		auto width = el->outer_width();
		if(is_row && !is_first)
		{
			width.max += gap;
			if(!wraps) width.min += gap;
		}
		is_first = false;
		if(!is_row)
		{
			ret.include(width);
			continue;
		}
		ret.max += width.max;
		ret.min = wraps ? std::max(ret.min, width.min) : ret.min + width.min;
	}
	return ret;
}

pixel_t render_item::render_to_fit(pixel_t x, pixel_t y, const containing_block_context& containing_block_size, formatting_context* fmt_ctx)
{
	// A table sizes itself from its columns, and an image from its picture.
	if(!css().get_width().is_predefined() || is_one_of(css().get_display(), display_table, display_inline_table) || src_el()->is_replaced())
	{
		return render(x, y, containing_block_size, fmt_ctx);
	}
	calc_outlines(containing_block_size.width);
	containing_block_context fitted = containing_block_size;
	fitted.fit_width = content_width().fit(containing_block_size.width - content_offset_width());
	render(x, y, fitted, fmt_ctx);
	return outer_width().min;
}
