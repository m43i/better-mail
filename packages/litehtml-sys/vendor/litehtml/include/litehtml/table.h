#ifndef LH_TABLE_H
#define LH_TABLE_H

#include <optional>
#include <vector>
#include <memory>
#include "borders.h"
#include "css_length.h"
#include "types.h"

namespace litehtml
{
	class render_item;
	class element;
	class css_properties;
	class document_container;

	struct table_row
	{
		using vector = std::vector<table_row>;

		pixel_t			height = 0;
		std::shared_ptr<render_item>	el_row;
		pixel_t			top = 0;
		pixel_t			bottom = 0;
		pixel_t			baseline = 0;	// Better Mail: of the cells on the baseline, from the top
		// Better Mail: the row or one of its cells has a height, or a share of the table's.
		bool			is_constrained = false;
		std::optional<float> percent;
		// Better Mail: a cell that goes on in the next rows starts here.
		bool			starts_rowspan = false;

		explicit table_row(const std::shared_ptr<render_item>& row) : el_row(row) {}
	};

	/**
	 * Better Mail: the rows of a thead, tbody or tfoot. Cells do not reach out of it.
	 */
	struct table_section
	{
		const element* el;
		int		first;
		int		end;	// behind the last row
	};

	struct table_column
	{
		using vector = std::vector<table_column>;

		pixel_t		min_width = 0;
		pixel_t		max_width = 0;
		pixel_t		width = 0;
		// Better Mail: the share of the table that cells ask for in percent.
		std::optional<float> percent;
		// Better Mail: in a table of fixed layout, the padding and borders that come on top of it.
		pixel_t		percent_edges = 0;
		// Better Mail: a cell or column element gives this column a width.
		bool		is_constrained = false;
		// Better Mail: a column that only cells from columns before it reach into takes no spacing.
		bool		is_merged = true;
		pixel_t		left = 0;
		pixel_t		right = 0;
	};

	struct table_cell
	{
		std::shared_ptr<render_item>	el;
		int				colspan = 1;
		int				rowspan = 1;
	};

	class table_grid
	{
	public:
		using rows = std::vector<std::vector<table_cell>>;
	private:
		int						m_rows_count;
		int						m_cols_count;
		rows					m_cells;
		table_column::vector	m_columns;
		table_row::vector		m_rows;
		std::vector<table_section> m_sections;
		std::vector<std::shared_ptr<element>> m_column_elements;
		std::vector<std::shared_ptr<render_item>> m_captions;
		pixel_t					m_top_captions_height;
		pixel_t					m_bottom_captions_height;
	public:
		// Better Mail: far wider than any letter, like the limit in browsers.
		static constexpr pixel_t widest = 1000000;

		table_grid() :
			m_rows_count(0),
			m_cols_count(0),
			m_top_captions_height(0),
			m_bottom_captions_height(0)
		{
		}

		void			clear();
		void			begin_row(const std::shared_ptr<render_item>& row);
		void			add_cell(const std::shared_ptr<render_item>& el);
		bool			is_rowspanned(int r, int c);
		void			finish();
		table_cell*		cell(int t_col, int t_row);
		table_column&	column(int c)	{ return m_columns[c];	}
		table_row&		row(int r)		{ return m_rows[r];		}
		std::vector<std::shared_ptr<render_item>>& captions()		{ return m_captions; }
		const std::vector<table_section>& sections() const { return m_sections; }

		int				rows_count() const	{ return m_rows_count;	}
		int				cols_count() const	{ return m_cols_count; }

		void			top_captions_height(pixel_t height) { m_top_captions_height = height; }
		pixel_t			top_captions_height() const { return m_top_captions_height; }
		void			bottom_captions_height(pixel_t height) { m_bottom_captions_height = height; }
		pixel_t			bottom_captions_height() const { return m_bottom_captions_height; }

		/**
		 * Better Mail: find the narrowest and widest width and the percentage of every column from its
		 * cells and column elements (CSS Tables 3, "computing column measures").
		 */
		void			measure_columns(bool is_fixed_layout, bool is_quirks_mode, pixel_t spacing);
		// Better Mail: the width of all columns together at their narrowest and at their widest.
		pixel_t			min_columns_width() const;
		pixel_t			max_columns_width(bool with_percentages) const;
		/**
		 * Better Mail: share the width of the table out to its columns (CSS Tables 3, "distributing
		 * width to columns").
		 */
		void			distribute_columns_width(pixel_t width, bool is_fixed_layout);
		// Better Mail: the columns that have spacing around them.
		int				spaced_columns() const;
		/** How many columns a column element stands for */
		static int		column_span(const element& column);
		void			add_column_element(const std::shared_ptr<element>& el) { m_column_elements.push_back(el); }
		void			calc_horizontal_positions(pixel_t bdr_space_x, bool is_rtl);
		void			calc_vertical_positions(pixel_t bdr_space_y);
		/**
		 * Better Mail: make every row as tall as its cells, its own height and its share of the
		 * table's height ask for, the way browsers share out what is left over. `height` is that of
		 * the table inside its border.
		 */
		void			calc_rows_height(pixel_t height, pixel_t spacing);
	private:
		bool			is_body(const table_section& section) const;
		struct row_growth
		{
			pixel_t		percent_base;
			bool		is_for_cell;
			pixel_t		spacing;
		};
		void			grow_rows(int first, int end, pixel_t height, const row_growth& how);
	};

	/**
	 * Better Mail: the borders that the cells, rows and sections of a table share with each other
	 * and with the table when its borders collapse.
	 */
	class table_borders
	{
		int					m_rows;
		int					m_cols;
		bool				m_is_rtl;
		std::vector<border>	m_across;	// above every row and below the last one
		std::vector<border>	m_down;		// before every column and behind the last one

		border&		across(int row, int col);
		border&		down(int row, int col);
		// The index of the edge on the left and on the right of some columns
		std::pair<int, int> sides(int col, int end) const { return m_is_rtl ? std::pair{end, col} : std::pair{col, end}; }
		// How far a border goes on past the point where it ends, half the width of those it meets.
		pixel_t		reach(int row, int col, bool is_across);
	public:
		// Finds the border at every edge and gives the cells their half of it.
		table_borders(table_grid& grid, const css_properties& table);
		// The half that is left to the table.
		margins		outer_half();
		void		draw(uint_ptr hdc, pixel_t x, pixel_t y, const position* clip, table_grid& grid, document_container* container);
	};
}

#endif  // LH_TABLE_H
