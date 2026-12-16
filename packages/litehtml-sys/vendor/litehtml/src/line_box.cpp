#include "html.h"
#include "line_box.h"
#include "element.h"
#include "render_item.h"
#include "types.h"
#include <algorithm>
#include <cmath>

using namespace litehtml;

namespace
{
	/**
	 * How far something on a line reaches above and below a baseline.
	 */
	struct extent
	{
		pixel_t above = 0;
		pixel_t below = 0;

		pixel_t height() const { return above + below; }
	};

	struct maybe_extent
	{
		extent value;
		bool is_empty = true;

		void include(const extent& other, pixel_t baseline = 0)
		{
			const extent moved{other.above - baseline, other.below + baseline};
			value.above = is_empty ? moved.above : std::max(value.above, moved.above);
			value.below = is_empty ? moved.below : std::max(value.below, moved.below);
			is_empty = false;
		}
	};

	pixel_t line_height_of(const css_properties& css)
	{
		return css.line_height().css_value.is_predefined() ? css.get_font_metrics().height : css.line_height().computed_value;
	}

	// A line-height spreads evenly around the glyphs, a whole number of pixels above them.
	extent line_extent(const css_properties& css, const css_properties& line)
	{
		const auto& fm = css.get_font_metrics();
		const pixel_t height = line_height_of(line.line_height().css_value.is_predefined() ? css : line);
		const pixel_t above = fm.ascent + std::floor((height - fm.ascent - fm.descent) / 2);
		return {above, height - above};
	}

	// An inline element, or the block itself, while its part of the line is aligned (CSS 2.2, 10.8).
	struct inline_level
	{
		const css_properties* css;
		size_t first = 0;			// its first piece on the line
		maybe_extent size;			// around its own baseline
		// Parts aligned with the top or the bottom of the line wait until its height is known.
		struct waiting { size_t first; size_t last; extent size; bool is_top; };
		std::vector<waiting> waiting_parts;

		inline_level(const css_properties& _css, size_t _first) : css(&_css), first(_first) {}

		void add_line() { size.include(line_extent(*css, *css)); }
	};

	bool is_aligned_with_line(const css_properties& css)
	{
		return is_one_of(css.get_vertical_align(), va_top, va_bottom) && css.get_vertical_align_by().is_predefined();
	}

	// The baseline of an inline block that clips its content is its bottom edge.
	pixel_t baseline_of(render_item& el)
	{
		const bool clips = el.css().get_overflow() != overflow_visible && el.css().get_display() == display_inline_block;
		return clips ? el.height() : el.get_last_baseline();
	}

	// The baseline of a part on the baseline of the element around it.
	pixel_t align_baseline(const css_properties& css, const extent& size, const font_metrics& parent)
	{
		const auto& by = css.get_vertical_align_by();
		if(!by.is_predefined()) return -by.calc_percent(line_height_of(css));
		switch(css.get_vertical_align())
		{
			case va_sub:			return parent.sub_shift;
			case va_super:			return -parent.super_shift;
			case va_middle:			return (size.above - size.below - parent.x_height) / 2;
			case va_baseline_middle: return (size.above - size.below) / 2;
			case va_text_top:		return size.above - parent.ascent;
			case va_text_bottom:	return parent.descent - size.below;
			default:				return 0;
		}
	}
}

// Spaces at the end of a line take no room, wherever the elements around them end. Returns the
// distance from the left edge of the line to its first piece.
pixel_t line_builder::place_horizontally(std::vector<inline_piece>& pieces, size_t first, size_t last, const line_place& place)
{
	for(size_t i = last; i-- > first && !pieces[i].is_content();)
	{
		if(pieces[i].kind == inline_piece::space)
		{
			pieces[i].width = 0;
			pieces[i].el->skip(true);
		}
	}
	pixel_t width = 0;
	int spaces = 0;
	for(size_t i = first; i < last; i++)
	{
		if(pieces[i].kind == inline_piece::floating) continue;
		width += pieces[i].width;
		if(pieces[i].kind == inline_piece::space && pieces[i].width > 0) spaces++;
	}
	const pixel_t rest = std::max((pixel_t) 0, place.right - place.left - width);
	auto align = m_css.get_text_align();
	if(m_css.is_rtl())
	{
		if(align == text_align_start || (align == text_align_justify && (place.is_last || !spaces))) align = text_align_right;
		else if(align == text_align_end) align = text_align_left;
	}
	switch(align)
	{
		case text_align_right:
		case text_align_end:
		case text_align_legacy_right:	return rest;
		case text_align_center:
		case text_align_legacy_center:	return rest / 2;
		case text_align_justify:
			if(!place.is_last && spaces)
			{
				for(size_t i = first; i < last; i++)
				{
					if(pieces[i].kind == inline_piece::space && pieces[i].width > 0) pieces[i].width += rest / (pixel_t) spaces;
				}
			}
			return 0;
		default:					return 0;
	}
}

// Text, boxes and inline elements stand on the baseline of the element around them, the line reaches
// from the highest to the lowest of them, and what is aligned with the top or the bottom of the line
// is placed last. Fills m_baselines, measured from the baseline of the block.
line_box line_builder::place_vertically(const std::vector<inline_piece>& pieces, size_t first, size_t last, const line_place& place)
{
	m_baselines.assign(last - first, 0);
	std::vector<inline_level> levels;
	levels.reserve(m_open.size() + 4);
	levels.emplace_back(m_css, first);
	if(m_has_strut) levels.back().add_line();

	const auto move = [&](size_t from, size_t to, pixel_t by)
	{
		for(size_t i = from; i < to; i++) m_baselines[i - first] += by;
	};
	const auto open_level = [&](const render_item& el, size_t at)
	{
		levels.emplace_back(el.css(), at);
		// Standards mode gives every inline element a line of its own font. Otherwise only text does.
		if(m_is_strict || el.content_offset_width() != 0) levels.back().add_line();
	};
	const auto close_level = [&](size_t end)
	{
		inline_level level = std::move(levels.back());
		levels.pop_back();
		inline_level& parent = levels.back();
		if(is_aligned_with_line(*level.css))
		{
			if(!level.size.is_empty)
				parent.waiting_parts.push_back({level.first, end, level.size.value, level.css->get_vertical_align() == va_top});
		} else
		{
			const pixel_t baseline = align_baseline(*level.css, level.size.value, parent.css->get_font_metrics());
			move(level.first, end, baseline);
			if(!level.size.is_empty) parent.size.include(level.size.value, baseline);
		}
		parent.waiting_parts.insert(parent.waiting_parts.end(), level.waiting_parts.begin(), level.waiting_parts.end());
	};

	for(const auto& el : m_open) open_level(*el, first);
	for(size_t i = first; i < last; i++)
	{
		auto& el = *pieces[i].el;
		const auto& css = el.css();
		switch(pieces[i].kind)
		{
		case inline_piece::inline_start:
			open_level(el, i);
			break;
		case inline_piece::inline_end:
			if(levels.size() > 1) close_level(i + 1);
			break;
		case inline_piece::text:
			{
				if(!m_is_strict) levels.back().add_line();
				extent fallback;
				if(el.src_el()->fallback_extent(fallback.above, fallback.below)) levels.back().size.include(fallback);
			}
			break;
		case inline_piece::line_break:
			// https://quirks.spec.whatwg.org/#the-line-height-calculation-quirk
			if(!m_has_strut && levels.back().size.is_empty) levels.back().size.include(line_extent(*levels.back().css, css));
			break;
		case inline_piece::space:
			// Spaces that show are text, those at the end of the line are gone.
			if(!m_is_strict && !el.skip()) levels.back().add_line();
			break;
		case inline_piece::box:
			{
				const pixel_t above = baseline_of(el);
				const extent size{above, el.height() - above};
				if(is_aligned_with_line(css))
				{
					levels.back().waiting_parts.push_back({i, i + 1, size, css.get_vertical_align() == va_top});
				} else
				{
					m_baselines[i - first] = align_baseline(css, size, levels.back().css->get_font_metrics());
					levels.back().size.include(size, m_baselines[i - first]);
				}
			}
			break;
		default:
			break;
		}
	}
	while(levels.size() > 1) close_level(last);

	extent line = levels.back().size.value;
	const auto& waiting_parts = levels.back().waiting_parts;
	for(const auto& part : waiting_parts)
	{
		if(part.is_top) line.below = std::max(line.below, part.size.height() - line.above);
		else line.above = std::max(line.above, part.size.height() - line.below);
	}
	for(const auto& part : waiting_parts)
	{
		move(part.first, part.last, part.is_top ? part.size.above - line.above : line.below - part.size.below);
	}
	line_box ret;
	ret.top = place.top;
	ret.height = line.height();
	ret.baseline = line.below;
	return ret;
}

// Where the pieces of a line go when some run from right to left: a simple form of the Unicode
// bidirectional algorithm that works on whole words. Empty when all run from left to right.
static std::vector<pixel_t> bidi_positions(const std::vector<inline_piece>& pieces, size_t first, size_t last, pixel_t left, bool is_rtl)
{
	const auto direction_of = [&](size_t i) { return pieces[i].kind == inline_piece::text ? pieces[i].el->src_el()->direction() : 0; };
	// What has no direction sees a number as right-to-left, unless the number follows other text.
	const auto side_of = [](int direction, int before)
	{
		if(direction != element::direction_number) return direction;
		return before > 0 ? 1 : -1;
	};
	bool has_rtl = is_rtl;
	for(size_t i = first; i < last && !has_rtl; i++) has_rtl = direction_of(i) < 0;
	if(!has_rtl) return {};

	// 0 and 2 run from left to right, 1 from right to left
	const int base = is_rtl ? 1 : 0;
	std::vector<int> levels(last - first, base);
	int before = is_rtl ? -1 : 1;
	for(size_t i = first; i < last;)
	{
		const int own = direction_of(i);
		if(own)
		{
			before = side_of(own, before);
			// A number runs from left to right in either.
			if(own == element::direction_number && before < 0) levels[i - first] = 2;
			else levels[i - first] = before < 0 ? 1 : is_rtl ? 2 : 0;
			i++;
			continue;
		}
		// What has no direction goes with its neighbours if they agree.
		size_t end = i;
		while(end < last && !direction_of(end)) end++;
		const bool agrees = end < last && side_of(direction_of(end), before) == before;
		for(; i < end; i++)
		{
			if(agrees) levels[i - first] = before < 0 ? 1 : is_rtl ? 2 : 0;
		}
	}
	std::vector<size_t> order(last - first);
	for(size_t i = 0; i < order.size(); i++) order[i] = i;
	for(int level = 2; level > 0; level--)
	{
		for(size_t i = 0; i < order.size();)
		{
			size_t end = i;
			while(end < order.size() && levels[order[end]] >= level) end++;
			std::reverse(order.begin() + (ptrdiff_t) i, order.begin() + (ptrdiff_t) end);
			i = end + 1;
		}
	}
	std::vector<pixel_t> ret(order.size());
	for(const size_t i : order)
	{
		ret[i] = left;
		if(pieces[first + i].kind != inline_piece::floating) left += pieces[first + i].width;
	}
	return ret;
}

line_box line_builder::place(std::vector<inline_piece>& pieces, size_t first, size_t last, const line_place& place, const containing_block_context& container)
{
	pixel_t x = place.left + place_horizontally(pieces, first, last, place);
	const line_box line = place_vertically(pieces, first, last, place);
	const pixel_t baseline = line.bottom() - line.baseline;

	// The part of each open inline element that is on this line
	struct open_box
	{
		std::shared_ptr<render_item> el;
		position box;
		pixel_t right;
	};
	const auto positions = bidi_positions(pieces, first, last, x, m_css.is_rtl());
	std::vector<open_box> boxes;
	boxes.reserve(m_open.size() + 4);
	const auto start_box = [&](const std::shared_ptr<render_item>& el, pixel_t left, pixel_t text_baseline)
	{
		const auto& fm = el->css().get_font_metrics();
		const pixel_t above = el->padding_top() + el->border_top();
		const pixel_t below = el->padding_bottom() + el->border_bottom();
		const auto offset = el->relative_offset(container);
		boxes.push_back({el, position(left + offset.x, text_baseline - fm.ascent - above + offset.y, 0, fm.text_height() + above + below), left + offset.x});
	};
	const auto end_box = [&](pixel_t right)
	{
		auto& last_box = boxes.back();
		if(positions.empty()) last_box.right = right + last_box.el->relative_offset(container).x;
		last_box.box.width = last_box.right - last_box.box.x;
		last_box.el->add_inline_box(last_box.box);
		boxes.pop_back();
	};

	for(const auto& el : m_open) start_box(el, x, baseline);
	for(size_t i = first; i < last; i++)
	{
		const auto& piece = pieces[i];
		if(!positions.empty() && piece.kind != inline_piece::floating)
		{
			x = positions[i - first];
			for(auto& open : boxes)
			{
				const bool is_first = open.box.x == open.right;
				open.box.x = is_first ? x : std::min(open.box.x, x);
				open.right = is_first ? x + piece.width : std::max(open.right, x + piece.width);
			}
		}
		const pixel_t at = baseline + m_baselines[i - first];
		auto& el = *piece.el;
		switch(piece.kind)
		{
		case inline_piece::inline_start:
			start_box(piece.el, x + el.margin_left(), at);
			break;
		case inline_piece::inline_end:
			if(!boxes.empty()) end_box(x + piece.width - el.margin_right());
			break;
		case inline_piece::floating:
			continue;
		case inline_piece::box:
			el.pos().x = x + el.content_offset_left();
			el.pos().y = at - baseline_of(el) + el.content_offset_top();
			el.apply_relative_shift(container);
			break;
		default:
			{
				const auto& fm = el.css().get_font_metrics();
				el.pos() = position(x, at - fm.ascent, piece.width, piece.kind == inline_piece::line_break ? 0 : fm.text_height());
				el.apply_relative_shift(container);
			}
			break;
		}
		x += piece.width;
	}
	m_open.clear();
	for(const auto& open : boxes) m_open.push_back(open.el);
	while(!boxes.empty()) end_box(x);
	return line;
}
