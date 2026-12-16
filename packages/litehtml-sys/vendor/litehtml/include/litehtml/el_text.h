#ifndef LH_EL_TEXT_H
#define LH_EL_TEXT_H

#include "element.h"
#include "document.h"

namespace litehtml
{
	class el_text : public element
	{
	protected:
		string			m_text;
		string			m_transformed_text;
		size			m_size;
		bool			m_use_transformed;
		bool			m_draw_spaces;
		int8_t			m_direction = 0;
		// Better Mail: the rest of a word that did not fit in its line
		std::shared_ptr<el_text> m_rest;
		bool			m_is_rest = false;
		pixel_t			m_kerning = 0;	// towards the next word or space
		pixel_t			m_above = 0;	// the line the fonts for missing letters need
		pixel_t			m_below = 0;
	public:
		el_text(const char* text, const document::ptr& doc);

		void				get_text(string& text) const override;
		void				compute_styles(bool recursive) override;
		bool				is_text() const override { return true; }
		int					direction() const override { return m_direction; }
		ptr					split_word(pixel_t available, bool takes_one) override;
		bool				join_word() override;
		pixel_t				widest_letter() override;
		bool				fallback_extent(pixel_t& above, pixel_t& below) const override;
		// Better Mail: words and spaces are separate runs, but a font kerns across them.
		void				kern_with(const el_text& next);

		void draw(uint_ptr hdc, pixel_t x, pixel_t y, const position *clip, const std::shared_ptr<render_item> &ri) override;
		string				dump_get_name() override;
		std::vector<std::tuple<string, string>> dump_get_attrs() override;
	protected:
		const string&		shown_text() const { return m_use_transformed ? m_transformed_text : m_text; }
		void				measure_text();
		// Better Mail: the part of compute_styles that only depends on the parent.
		void				compute_css(const element::ptr& el_parent);
		void				get_content_size(size& sz, pixel_t max_width) override;
	};
}

#endif  // LH_EL_TEXT_H
