#include "render_inline_context.h"
#include "document.h"
#include "types.h"

using namespace litehtml;

// Better Mail: the whole line layout is rewritten, see line_box.h.

void render_item_inline_context::collect_pieces(render_item& parent, std::vector<inline_piece>& pieces)
{
	// A list, so new parts of a word can join it on the way.
	for(const auto& child : parent.children())
	{
		const auto& css = child->css();
		if(css.get_display() == display_none) continue;
		if(css.get_float() != float_none)
		{
			pieces.emplace_back(child, inline_piece::floating);
			continue;
		}
		child->skip(false);
		if(css.get_display() == display_inline)
		{
			child->clear_inline_boxes();
			pieces.emplace_back(child, inline_piece::inline_start);
			pieces.back().width = child->content_offset_left();
			collect_pieces(*child, pieces);
			pieces.emplace_back(child, inline_piece::inline_end);
			pieces.back().width = child->content_offset_right();
		} else if(child->src_el()->is_break())
		{
			pieces.emplace_back(child, inline_piece::line_break);
		} else if(css.get_display() == display_inline_text)
		{
			if(!child->src_el()->join_word()) continue;
			litehtml::size sz;
			child->src_el()->get_content_size(sz, 0);
			pieces.emplace_back(child, child->src_el()->is_white_space() ? inline_piece::space : inline_piece::text);
			pieces.back().width = sz.width;
		} else if(child->src_el()->is_inline_box())
		{
			pieces.emplace_back(child, inline_piece::box);
		}
	}
}

pixel_t render_item_inline_context::first_line_indent(const containing_block_context& self_size) const
{
	pixel_t ret = 0;
	if(css().get_text_indent().val() != 0)
	{
		ret += css().get_text_indent().calc_percent(self_size.width);
	}
	return ret;
}

pixel_t render_item_inline_context::_render_content(pixel_t /*x*/, pixel_t /*y*/, bool /*second_pass*/, const containing_block_context &self_size, formatting_context* fmt_ctx)
{
	// Widths are sums of fractions. What is this close to fitting fits.
	constexpr pixel_t tolerance = 1.0f / 64;

	m_lines.clear();
	std::vector<inline_piece> pieces;
	collect_pieces(*this, pieces);

	// Margins of inline elements leave a line empty in quirks mode.
	const bool is_quirky = src_el()->get_document()->mode() == quirks_mode;
	const bool is_strict = src_el()->get_document()->mode() == no_quirks_mode;
	line_builder lines(css(), is_strict, is_strict || css().get_display() == display_list_item);
	std::vector<size_t> late_floats;
	pixel_t top = 0;
	pixel_t widest = 0;
	pixel_t marker = inside_marker_width();
	for(size_t first = 0; first < pieces.size();)
	{
		const pixel_t indent = marker + (first == 0 ? first_line_indent(self_size) : 0);
		line_builder::line_place place{top, 0, 0, false};
		pixel_t available = 0;
		const auto measure_place = [&]
		{
			fmt_ctx->get_line_left_right(place.top, self_size.render_width, place.left, place.right);
			place.left += indent;
			available = place.right - place.left + tolerance;
		};
		measure_place();

		pixel_t width = 0;						// of the line so far
		pixel_t spaces = 0;						// at its end
		const render_item* before = nullptr;	// the last word or box, or the space after it
		bool has_content = false;
		bool ends_with_space = false;
		bool has_edges = false;					// an inline element with padding keeps an empty line open
		std::shared_ptr<render_item> line_break;
		size_t next_start = first;				// where the next word starts, with the elements around it
		size_t can_end = 0;						// the last place the line can end at
		size_t last = pieces.size();
		late_floats.clear();

		for(size_t i = first; i < last; i++)
		{
			auto& piece = pieces[i];
			auto& el = *piece.el;
			switch(piece.kind)
			{
			case inline_piece::floating:
				if(piece.is_rendered) continue;
				el.render_to_fit(0, 0, self_size, fmt_ctx);
				// A float that does not fit beside the line goes below it.
				if(has_content && el.width() > available - (width - spaces))
				{
					late_floats.push_back(i);
					continue;
				}
				piece.is_rendered = true;
				place_float(piece.el, place.top, self_size, fmt_ctx);
				measure_place();
				continue;
			case inline_piece::line_break:
				line_break = piece.el;
				// Elements that end behind a line break end on its line.
				for(last = i + 1; last < pieces.size() && is_one_of(pieces[last].kind, inline_piece::inline_end, inline_piece::space); last++)
				{
					if(pieces[last].kind == inline_piece::space) pieces[last].width = 0;
				}
				i = last;
				continue;
			case inline_piece::space:
				{
					// Spaces at the start of a line and after other spaces take no room.
					const bool is_shown = has_content && !ends_with_space;
					el.skip(!is_shown);
					litehtml::size sz;
					if(is_shown) el.src_el()->get_content_size(sz, 0);
					piece.width = sz.width;
					if(!is_shown)
					{
						// Behind a space that does not wrap, the line can end at this one.
						if(has_content && before && !can_end_line(*before, el)) before = &el, next_start = i + 1;
						continue;
					}
					// In front of a space that does not wrap, a line can end behind an image or box only.
					if(!el.css().wraps_lines() && before && before->css().get_display() != display_inline_text && can_end_line(*before, el))
					{
						can_end = next_start;
					}
					spaces = sz.width;
					ends_with_space = true;
					width += sz.width;
					before = &el;
					next_start = i + 1;
				}
				continue;
			case inline_piece::inline_start:
				width += piece.width;
				has_edges = has_edges || piece.width - (is_quirky ? el.margin_left() : 0) != 0;
				continue;
			case inline_piece::inline_end:
				has_edges = has_edges || piece.width - (is_quirky ? el.margin_right() : 0) != 0;
				if(piece.width > 0 && can_end && width - spaces + piece.width > available)
				{
					last = can_end;
					continue;
				}
				width += piece.width;
				next_start = i + 1;
				continue;
			case inline_piece::box:
				if(!piece.is_rendered)
				{
					el.render_to_fit(0, 0, self_size, fmt_ctx);
					piece.width = el.width();
					piece.is_rendered = true;
				}
				break;
			case inline_piece::text:
				break;
			}

			if(before && can_end_line(*before, el)) can_end = next_start;
			// Preserved spaces hang over the end of a line.
			const bool is_text = piece.kind == inline_piece::text;
			const bool hangs = is_text && el.src_el()->is_space() && el.css().get_white_space() != white_space_pre;
			if(width + piece.width > available && !hangs)
			{
				const bool breaks_anywhere = is_text && el.css().get_word_break() == word_break_break_all;
				if(can_end && !breaks_anywhere)
				{
					last = can_end;
					continue;
				}
				// The first word or box moves down to where the floats leave it room.
				while(!has_content && width + piece.width > available && place.right - place.left + indent < self_size.render_width)
				{
					const pixel_t below = fmt_ctx->find_next_line_top(place.top, width + piece.width + indent, self_size.render_width);
					if(below <= place.top) break;
					place.top = below;
					measure_place();
				}
				// Or below the marker of its list item.
				if(marker > 0 && !has_content)
				{
					last = first;
					continue;
				}
				if(is_text && width + piece.width > available && el.css().breaks_words())
				{
					if(const auto rest = el.split_word(available - width, !has_content))
					{
						litehtml::size sz;
						el.src_el()->get_content_size(sz, 0);
						width += piece.width = sz.width;
						inline_piece next(rest, inline_piece::text);
						rest->src_el()->get_content_size(sz, 0);
						next.width = sz.width;
						has_content = true;
						last = i + 1;
						pieces.insert(pieces.begin() + (ptrdiff_t) last, std::move(next));
						continue;
					}
					if(can_end)
					{
						last = can_end;
						continue;
					}
				}
			}
			width += piece.width;
			spaces = 0;
			ends_with_space = false;
			has_content = true;
			before = &el;
			next_start = i + 1;
		}

		place.is_last = line_break || last == pieces.size();
		const line_box line = lines.place(pieces, first, last, place, self_size);
		if(has_content || has_edges || line_break || marker > 0)
		{
			m_lines.push_back(line);
			top = line.bottom();
			widest = std::max(widest, width - spaces + indent);
		}
		for(const size_t late : late_floats)
		{
			if(late >= last) continue;
			pieces[late].is_rendered = true;
			place_float(pieces[late].el, top, self_size, fmt_ctx);
		}
		if(line_break) top = fmt_ctx->get_cleared_top(line_break, top);
		first = last;
		marker = 0;
	}
	m_pos.height = top;
	if(css().get_line_clamp() > 0 && m_lines.size() > (size_t) css().get_line_clamp())
	{
		m_pos.height = m_lines[css().get_line_clamp() - 1].bottom();
	}
	return widest;
}

void render_item_inline_context::shift_children(render_item& parent, pixel_t shift)
{
	for(const auto& child : parent.children())
	{
		child->y_shift(shift);
		if(child->css().get_display() == display_inline) shift_children(*child, shift);
	}
}

void render_item_inline_context::shift_content(pixel_t shift)
{
	for(auto& line : m_lines) line.top += shift;
	shift_children(*this, shift);
}

pixel_t render_item_inline_context::get_first_baseline()
{
	if(m_lines.empty()) return height() - margin_bottom();
	return m_lines.front().bottom() - m_lines.front().baseline + content_offset_top();
}

pixel_t render_item_inline_context::get_last_baseline()
{
	if(m_lines.empty()) return height();
	return m_lines.back().bottom() - m_lines.back().baseline + content_offset_top();
}
