// Better Mail: collapsed borders. Neighbouring cells share one border, the strongest of those that
// meet at the edge, and each side of the edge makes room for half of it (CSS 2.1 §17.6.2).
#include "document.h"
#include "document_container.h"
#include "element.h"
#include "render_item.h"
#include "table.h"
#include "types.h"
#include <algorithm>
#include <cmath>

using namespace litehtml;

namespace
{
	int style_rank(border_style style)
	{
		switch(style)
		{
		case border_style_double:	return 8;
		case border_style_solid:	return 7;
		case border_style_dashed:	return 6;
		case border_style_dotted:	return 5;
		case border_style_ridge:	return 4;
		case border_style_outset:	return 3;
		case border_style_groove:	return 2;
		case border_style_inset:	return 1;
		default:					return 0;
		}
	}

	bool is_stronger(const border& a, const border& b)
	{
		if(a.width != b.width) return a.width > b.width;
		return a.width > 0 && style_rank(a.style) > style_rank(b.style);
	}

	bool is_same(const border& a, const border& b)
	{
		return a.width == b.width && a.style == b.style && a.color == b.color;
	}

	// Let the border of one box compete for an edge. Stronger boxes have to come first.
	void compete(border& edge, const css_border& own)
	{
		if(edge.style == border_style_hidden) return;
		if(own.style == border_style_hidden || is_stronger(own, edge)) edge = own;
	}
}

border& table_borders::across(int row, int col)	{ return m_across[row * m_cols + col]; }
border& table_borders::down(int row, int col)	{ return m_down[row * (m_cols + 1) + col]; }

table_borders::table_borders(table_grid& grid, const css_properties& table) :
	m_rows(grid.rows_count()),
	m_cols(grid.cols_count()),
	m_is_rtl(table.is_rtl()),
	m_across((m_rows + 1) * m_cols),
	m_down(m_rows * (m_cols + 1))
{
	const auto surround = [&](int top, int left, int bottom, int right, const css_borders& own)
	{
		for(int col = left; col < right; col++)
		{
			compete(across(top, col), own.top);
			compete(across(bottom, col), own.bottom);
		}
		for(int row = top; row < bottom; row++)
		{
			const auto [start, end] = sides(left, right);
			compete(down(row, start), own.left);
			compete(down(row, end), own.right);
		}
	};
	const auto end_of = [&](const table_cell& cell, int row, int col)
	{
		return std::pair{std::min(row + cell.rowspan, m_rows), std::min(col + cell.colspan, m_cols)};
	};
	for(int row = 0; row < m_rows; row++)
	{
		for(int col = 0; col < m_cols; col++)
		{
			const auto& cell = *grid.cell(col, row);
			if(!cell.el) continue;
			const auto [bottom, right] = end_of(cell, row, col);
			surround(row, col, bottom, right, cell.el->css().get_borders());
		}
	}
	if(!m_cols) return;

	// The borders of rows and of the table do not cross the cells that span them.
	std::vector<bool> is_inside_across(m_across.size(), false);
	for(int row = 0; row < m_rows; row++)
	{
		for(int col = 0; col < m_cols; col++)
		{
			const auto& cell = *grid.cell(col, row);
			if(!cell.el) continue;
			const auto [bottom, right] = end_of(cell, row, col);
			for(int r = row + 1; r < bottom; r++)
			{
				for(int c = col; c < right; c++) is_inside_across[r * m_cols + c] = true;
			}
		}
	}
	const auto surround_rows = [&](int top, int bottom, const css_borders& own)
	{
		for(int col = 0; col < m_cols; col++)
		{
			if(!is_inside_across[top * m_cols + col]) compete(across(top, col), own.top);
			if(!is_inside_across[bottom * m_cols + col]) compete(across(bottom, col), own.bottom);
		}
		for(int row = top; row < bottom; row++)
		{
			const auto [start, end] = sides(0, m_cols);
			compete(down(row, start), own.left);
			compete(down(row, end), own.right);
		}
	};
	for(int row = 0; row < m_rows; row++)
	{
		surround_rows(row, row + 1, grid.row(row).el_row->css().get_borders());
	}
	for(const auto& section : grid.sections())
	{
		if(section.el) surround_rows(section.first, section.end, section.el->css().get_borders());
	}
	surround_rows(0, m_rows, table.get_borders());

	for(int row = 0; row < m_rows; row++)
	{
		for(int col = 0; col < m_cols; col++)
		{
			const auto& cell = *grid.cell(col, row);
			if(!cell.el) continue;
			const auto [bottom, right] = end_of(cell, row, col);
			margins own;
			for(int c = col; c < right; c++)
			{
				own.top = std::max(own.top, across(row, c).width / 2);
				own.bottom = std::max(own.bottom, across(bottom, c).width / 2);
			}
			for(int r = row; r < bottom; r++)
			{
				const auto [before, behind] = sides(col, right);
				own.left = std::max(own.left, down(r, before).width / 2);
				own.right = std::max(own.right, down(r, behind).width / 2);
			}
			cell.el->collapse_borders(own);
		}
	}
}

margins table_borders::outer_half()
{
	margins ret;
	for(int col = 0; col < m_cols && m_rows; col++)
	{
		ret.top = std::max(ret.top, across(0, col).width / 2);
		ret.bottom = std::max(ret.bottom, across(m_rows, col).width / 2);
	}
	for(int row = 0; row < m_rows && m_cols; row++)
	{
		const auto [before, behind] = sides(0, m_cols);
		ret.left = std::max(ret.left, down(row, before).width / 2);
		ret.right = std::max(ret.right, down(row, behind).width / 2);
	}
	return ret;
}

// Where borders cross, the strongest goes through and the others stop at it.
pixel_t table_borders::reach(int row, int col, bool is_across)
{
	border horizontal;
	border vertical;
	const auto take = [](border& strongest, const border& other)
	{
		if(is_stronger(other, strongest)) strongest = other;
	};
	if(col > 0) take(horizontal, across(row, col - 1));
	if(col < m_cols) take(horizontal, across(row, col));
	if(row > 0) take(vertical, down(row - 1, col));
	if(row < m_rows) take(vertical, down(row, col));
	const bool is_across_through = !is_stronger(vertical, horizontal);
	const pixel_t half = (is_across ? vertical : horizontal).width / 2;
	return is_across_through == is_across ? half : -half;
}

void table_borders::draw(uint_ptr hdc, pixel_t x, pixel_t y, const position* clip, table_grid& grid, document_container* container)
{
	if(!m_rows || !m_cols) return;
	const auto col_x = [&](int col)
	{
		const auto& column = grid.column(std::min(col, m_cols - 1));
		return x + ((col < m_cols) != m_is_rtl ? column.left : column.right);
	};
	const auto row_y = [&](int row) { return y + (row < m_rows ? grid.row(row).top : grid.row(m_rows - 1).bottom); };
	const auto draw_line = [&](const border& own, bool is_across, pixel_t center, pixel_t from, pixel_t to)
	{
		const pixel_t start = std::round(center - own.width / 2);
		if(from > to) std::swap(from, to);
		from = std::round(from);
		to = std::round(to);
		if(to <= from) return;
		const position box = is_across ? position(from, start, to - from, own.width) : position(start, from, own.width, to - from);
		if(!box.does_intersect(clip)) return;
		borders line;
		border& side = is_across ? line.top : line.left;
		side		 = own;
		// Neither side of a shared line is the outer one, so the line itself is shaded.
		if(own.style == border_style_inset) side.style = border_style_ridge;
		if(own.style == border_style_outset) side.style = border_style_groove;
		container->draw_borders(hdc, line, box, false);
	};
	for(int row = 0; row <= m_rows; row++)
	{
		for(int col = 0; col < m_cols;)
		{
			const border& own = across(row, col);
			const int first = col++;
			if(own.width <= 0) continue;
			while(col < m_cols && is_same(own, across(row, col)) && reach(row, col, true) >= 0) col++;
			const pixel_t ahead = m_is_rtl ? -1 : 1;
			draw_line(own, true, row_y(row), col_x(first) - ahead * reach(row, first, true), col_x(col) + ahead * reach(row, col, true));
		}
	}
	for(int col = 0; col <= m_cols; col++)
	{
		for(int row = 0; row < m_rows;)
		{
			const border& own = down(row, col);
			const int first = row++;
			if(own.width <= 0) continue;
			while(row < m_rows && is_same(own, down(row, col)) && reach(row, col, false) >= 0) row++;
			draw_line(own, false, col_x(col), row_y(first) - reach(first, col, false), row_y(row) + reach(row, col, false));
		}
	}
}
