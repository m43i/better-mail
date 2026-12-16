#include "html.h"
#include "el_text.h"
#include "render_item.h"
#include "document_container.h"
#include <algorithm>

// Better Mail: the direction of the first letter that has one, or `direction_number`.
static int8_t direction_of(const litehtml::string& text)
{
	int8_t without_letters = 0;
	for(size_t i = 0; i < text.size(); i++)
	{
		const auto byte = (unsigned char) text[i];
		if(byte < 0x80)
		{
			if((byte | 0x20) >= 'a' && (byte | 0x20) <= 'z') return 1;
			if(byte >= '0' && byte <= '9') without_letters = litehtml::element::direction_number;
			continue;
		}
		if(byte < 0xc3) continue;
		const auto next = i + 1 < text.size() ? (unsigned char) text[i + 1] : 0;
		const auto third = i + 2 < text.size() ? (unsigned char) text[i + 2] : 0;
		// Hebrew, Arabic and their neighbours, and the older forms of their letters
		if((byte >= 0xd6 && byte <= 0xdf && !(byte == 0xd6 && next < 0x90)) || (byte == 0xe0 && next >= 0xa0 && next <= 0xa3)) return -1;
		if(byte == 0xe2 && next == 0x80 && third == 0x8f) return -1;
		if(byte == 0xef && ((next == 0xac && third >= 0x9d) || (next >= 0xad && next <= 0xb7) || (next >= 0xb9 && next <= 0xbb))) return -1;
		// Punctuation and symbols
		if(byte == 0xe2 || byte == 0xef || byte == 0xf0)
		{
			i += byte == 0xf0 ? 3 : 2;
			continue;
		}
		return 1;
	}
	return without_letters;
}

litehtml::el_text::el_text(const char* text, const document::ptr& doc) : element(doc)
{
	if(text)
	{
		m_text = text;
		m_direction = direction_of(m_text);
	}
	m_use_transformed	= false;
	m_draw_spaces		= true;
	static const auto initial = []
		{
			auto css = std::make_shared<css_properties>();
			css->set_display(display_inline_text);
			return css;
		}();
	m_css = initial;
}

void litehtml::el_text::get_content_size( size& sz, pixel_t /*max_width*/ )
{
	sz = m_size;
}

void litehtml::el_text::get_text( string& text ) const
{
	text += m_text;
}

void litehtml::el_text::compute_css(const element::ptr& el_parent)
{
	if (el_parent)
	{
		css_w().line_height_w() = el_parent->css().line_height();
		css_w().set_font(el_parent->css().get_font());
		css_w().set_font_metrics(el_parent->css().get_font_metrics());
		css_w().set_white_space(el_parent->css().get_white_space());
		css_w().set_text_transform(el_parent->css().get_text_transform());
		css_w().set_word_wrapping(el_parent->css());
	}
	css_w().set_display(display_inline_text);
	css_w().set_float(float_none);

	element::ptr p = el_parent;
	while(p && p->css().get_display() == display_inline)
	{
		if(p->css().get_position() == element_position_relative)
		{
			css_w().set_offsets(p->css().get_offsets());
			css_w().set_position(element_position_relative);
			break;
		}
		p = p->parent();
	}
	if(p)
	{
		css_w().set_position(element_position_static);
	}
}

void litehtml::el_text::compute_styles(bool /*recursive*/)
{
	element::ptr el_parent = parent();
	// Better Mail: every run in the same parent has the same style, so the first one computes it.
	if (el_parent && el_parent->text_css())
	{
		m_css = el_parent->text_css();
	} else
	{
		compute_css(el_parent);
		if (el_parent)
		{
			el_parent->text_css() = m_css;
		}
	}

	if(css().get_text_transform() != text_transform_none)
	{
		m_transformed_text	= m_text;
		m_use_transformed = true;
		get_document()->container()->transform_text(m_transformed_text, css().get_text_transform());
	} else
	{
		m_use_transformed = false;
	}

	if(is_white_space())
	{
		m_transformed_text = " ";
		m_use_transformed = true;
	} else
	{
		if(m_text == "\t")
		{
			m_transformed_text = "    ";
			m_use_transformed = true;
		}
		if(m_text == "\n" || m_text == "\r")
		{
			m_transformed_text = "";
			m_use_transformed = true;
		}
	}

	font_metrics fm;
	uint_ptr font = 0;
	if (el_parent)
	{
		font = el_parent->css().get_font();
		fm = el_parent->css().get_font_metrics();
	}
	if(is_break() || !font)
	{
		m_size.height	= 0;
		m_size.width	= 0;
	} else
	{
		m_size.height	= fm.text_height();
		m_size.width	= get_document()->container()->text_width(m_use_transformed ? m_transformed_text.c_str() : m_text.c_str(), font);
		// Better Mail: litehtml lays out each inter-word space as a separate run.
		if(is_space())
		{
			m_size.width = std::max(0.f, m_size.width + el_parent->css().get_word_spacing());
		}
	}
	m_draw_spaces = fm.draw_spaces;
	m_kerning = 0;
	m_above = m_below = 0;
	const string& shown = shown_text();
	if(font && css().line_height().css_value.is_predefined() && std::any_of(shown.begin(), shown.end(), [](char c) { return (unsigned char) c >= 0x80; }))
	{
		get_document()->container()->fallback_extent(shown.c_str(), font, m_above, m_below);
	}
}

bool litehtml::el_text::fallback_extent(pixel_t& above, pixel_t& below) const
{
	above = m_above;
	below = m_below;
	return m_above != 0 || m_below != 0;
}

void litehtml::el_text::kern_with(const el_text& next)
{
	const auto el_parent = parent();
	const uint_ptr font = el_parent ? el_parent->css().get_font() : 0;
	const string& shown = shown_text();
	const string& after = next.shown_text();
	if(!font || shown.empty() || after.empty()) return;
	const auto is_start = [](char c) { return ((unsigned char) c & 0xC0) != 0x80; };
	size_t last = shown.size() - 1;
	while(last > 0 && !is_start(shown[last])) last--;
	size_t end = 1;
	while(end < after.size() && !is_start(after[end])) end++;
	m_kerning = get_document()->kerning(font, shown.substr(last), after.substr(0, end));
	m_size.width += m_kerning;
}

void litehtml::el_text::measure_text()
{
	const auto el_parent = parent();
	const uint_ptr font = el_parent ? el_parent->css().get_font() : 0;
	m_size.width = font && !m_text.empty() ? get_document()->container()->text_width(shown_text().c_str(), font) : 0;
	// What was split off is the next word now, and its end is the end of this one.
	if(!m_is_rest && (!m_rest || m_rest->m_text.empty())) m_size.width += m_kerning;
}

litehtml::element::ptr litehtml::el_text::split_word(pixel_t available, bool takes_one)
{
	const auto el_parent = parent();
	const uint_ptr font = el_parent ? el_parent->css().get_font() : 0;
	if(!font || is_space() || (m_use_transformed && m_transformed_text.size() != m_text.size())) return nullptr;

	// The byte offsets a cut can be at
	const string& shown = shown_text();
	std::vector<size_t> cuts;
	for(size_t i = 1; i < shown.size(); i++)
	{
		if(((unsigned char) shown[i] & 0xC0) != 0x80) cuts.push_back(i);
	}
	size_t fitting = 0;
	size_t too_many = cuts.size() + 1;
	while(fitting + 1 < too_many)
	{
		const size_t middle = (fitting + too_many) / 2;
		const bool fits = get_document()->container()->text_width(shown.substr(0, cuts[middle - 1]).c_str(), font) <= available;
		(fits ? fitting : too_many) = middle;
	}
	if(cuts.empty()) return nullptr;
	if(fitting == 0)
	{
		if(!takes_one) return nullptr;
		fitting = 1;
	}
	const size_t cut = cuts[fitting - 1];

	if(!m_rest)
	{
		m_rest = std::make_shared<el_text>("", get_document());
		m_rest->m_is_rest = true;
		el_parent->insert_after(shared_from_this(), m_rest);
	}
	m_rest->m_css = m_css;
	m_rest->m_use_transformed = m_use_transformed;
	m_rest->m_draw_spaces = m_draw_spaces;
	m_rest->m_size.height = m_size.height;
	m_rest->m_text = m_text.substr(cut);
	m_text.resize(cut);
	if(m_use_transformed)
	{
		m_rest->m_transformed_text = m_transformed_text.substr(cut);
		m_transformed_text.resize(cut);
	}
	measure_text();
	m_rest->measure_text();
	return m_rest;
}

litehtml::pixel_t litehtml::el_text::widest_letter()
{
	const auto el_parent = parent();
	const uint_ptr font = el_parent ? el_parent->css().get_font() : 0;
	if(!font || is_space()) return m_size.width;
	const string& shown = shown_text();
	pixel_t widest = 0;
	for(size_t i = 0; i < shown.size();)
	{
		size_t next = i + 1;
		while(next < shown.size() && ((unsigned char) shown[next] & 0xC0) == 0x80) next++;
		widest = std::max(widest, get_document()->letter_width(font, shown.substr(i, next - i)));
		i = next;
	}
	return widest;
}

bool litehtml::el_text::join_word()
{
	if(m_rest && !m_rest->m_text.empty())
	{
		m_rest->join_word();
		m_text += m_rest->m_text;
		m_transformed_text += m_rest->m_transformed_text;
		m_rest->m_text.clear();
		m_rest->m_transformed_text.clear();
		m_rest->m_size.width = 0;
		measure_text();
	}
	return !m_is_rest;
}

void litehtml::el_text::draw(uint_ptr hdc, pixel_t x, pixel_t y, const position *clip, const std::shared_ptr<render_item> &ri)
{
	if(is_white_space() && !m_draw_spaces)
	{
		return;
	}

	position pos = ri->pos();
	pos.x	+= x;
	pos.y	+= y;
	// Better Mail: adjacent words and spaces must share a pixel edge so their underlines meet.
	const auto right = std::round(pos.right());
	pos.round();
	pos.width = right - pos.x;

	if(pos.does_intersect(clip))
	{
		element::ptr el_parent = parent();
		if (el_parent)
		{
			document::ptr doc = get_document();

			uint_ptr font = el_parent->css().get_font();
			if(font)
			{
				web_color color = el_parent->css().get_color();
				doc->container()->draw_text(hdc, m_use_transformed ? m_transformed_text.c_str() : m_text.c_str(), font,
											color, pos);
			}
		}
	}
}

litehtml::string litehtml::el_text::dump_get_name()
{
	return "text: \"" + get_escaped_string(m_text) + "\"";
}

std::vector<std::tuple<litehtml::string, litehtml::string>> litehtml::el_text::dump_get_attrs()
{
	return {};
}
